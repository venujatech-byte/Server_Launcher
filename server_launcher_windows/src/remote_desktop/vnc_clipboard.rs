use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use image::ImageEncoder;
use sha2::{Digest, Sha256};

use super::clipboard_image::{validate_image, ClipboardImage};
use crate::config::SshRemoteHost;

#[derive(Default)]
struct Mailbox {
    outgoing: Option<ClipboardImage>,
    incoming: Option<ClipboardImage>,
    notice: Option<String>,
    files: Option<Vec<String>>,
    remote_photo: Option<(u64, String)>,
    received_image_bytes: u64,
    sending_image: bool,
    photo_result: Option<(u64, Result<ClipboardImage, String>)>,
}

pub(super) struct VncClipboard {
    mailbox: Arc<Mutex<Mailbox>>,
    stopped: Arc<AtomicBool>,
    worker: thread::Thread,
}

impl VncClipboard {
    pub(super) fn start(
        host: SshRemoteHost,
        display: u16,
        xrdp: bool,
        receive_files: bool,
        receive_images: Arc<AtomicBool>,
        limit: usize,
        ctx: egui::Context,
    ) -> Result<Self, &'static str> {
        if display > 999 {
            return Err("Invalid X11 display for clipboard images.");
        }
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
        let stopped = Arc::new(AtomicBool::new(false));
        let worker_mailbox = mailbox.clone();
        let worker_stopped = stopped.clone();
        let worker = thread::spawn(move || {
            let mut previous = None;
            let mut last_error = None;
            let mut poll_before_retry = false;
            let mut last_files = Vec::new();
            let max_png = limit + 65536;
            let xclip = format!("xclip -display :{display} -selection clipboard");
            let prefix = format!(r#"command -v xclip >/dev/null 2>&1 || exit 127
# Reuse the exact display's cookie when the desktop uses a non-default authority file.
for pid in $(ps -u "$(id -u)" -o pid=); do
    vars=$(tr '\000' '\n' 2>/dev/null </proc/"$pid"/environ | grep -e '^DISPLAY=' -e '^XAUTHORITY=') || continue
    printf '%s\n' "$vars" | grep -qx -e 'DISPLAY=:{display}' -e 'DISPLAY=:{display}.0' || continue
    auth=$(printf '%s\n' "$vars" | sed -n 's/^XAUTHORITY=//p' | head -n 1)
    case "$auth" in
        /*) [ -r "$auth" ] || continue ;;
        *) continue ;;
    esac
    export XAUTHORITY="$auth"
    break
done
"#);
            // The selection owner survives the SSH command. Close its inherited output
            // descriptors so SSH can finish while xclip continues serving paste requests.
            let prefix = if xrdp {
                format!("{prefix}ps -u $(id -u) -o comm=,args= | grep -Eq '^Xorg[[:space:]].*[[:space:]]:{display}[[:space:]].*-config[[:space:]]+([^[:space:]]*/)?xrdp/' || exit 125; ")
            } else {
                prefix
            };
            let push = format!(
                "{prefix}{xclip} -target image/png -silent -in >/dev/null 2>&1 || exit 1; \
                 if command -v sha256sum >/dev/null 2>&1; then \
                     {xclip} -target image/png -out | head -c {} | sha256sum; \
                 fi",
                max_png + 1,
            );
            // shortcut: polls over SSH once per second; use a persistent helper if connection setup dominates.
            while !worker_stopped.load(Ordering::Acquire) {
                let (outgoing, remote_photo) = {
                    let mut mailbox = worker_mailbox.lock().unwrap();
                    let outgoing = if std::mem::take(&mut poll_before_retry) {
                        None
                    } else {
                        mailbox.outgoing.take()
                    };
                    let remote_photo = if outgoing.is_none() { mailbox.remote_photo.take() } else { None };
                    (outgoing, remote_photo)
                };
                let result = if let Some(ref image) = outgoing {
                    worker_mailbox.lock().unwrap().sending_image = true;
                    ctx.request_repaint();
                    let result = encode_png(image, limit, max_png).and_then(|png| {
                        let output = exchange(&host, &push, Some(&png), max_png, &worker_stopped, None)?;
                        if !output.status.success() {
                            return Err(
                                "Could not write the remote X11 image clipboard.".to_owned()
                            );
                        }
                        let digest = Sha256::digest(&png);
                        if !output.stdout.is_empty() {
                            let reported = std::str::from_utf8(&output.stdout)
                                .ok().and_then(|line| line.split_whitespace().next());
                            if reported != Some(format!("{digest:x}").as_str()) {
                                return Err("The remote clipboard changed before the image could be verified. Retrying.".to_owned());
                            }
                        }
                        previous = Some(digest);
                        worker_mailbox.lock().unwrap().notice =
                            Some("Image available on the remote clipboard.".into());
                        ctx.request_repaint();
                        Ok(())
                    });
                    worker_mailbox.lock().unwrap().sending_image = false;
                    ctx.request_repaint();
                    result
                } else if let Some((revision, path)) = remote_photo {
                    if receive_images.load(Ordering::Acquire) {
                        let result = read_remote_photo(&host, &path, limit, &worker_stopped);
                        worker_mailbox.lock().unwrap().photo_result = Some((revision, result));
                        ctx.request_repaint();
                    }
                    Ok(())
                } else if receive_files || receive_images.load(Ordering::Acquire) {
                    let images = receive_images.load(Ordering::Acquire);
                    let previous_hash =
                        previous.map_or_else(String::new, |digest| format!("{digest:x}"));
                    let pull = format!(
                        "{prefix}{}",
                        pull_command(&xclip, max_png + 1, &previous_hash, images, receive_files && !images),
                    );
                    let report = |bytes| {
                        // The unchanged marker is ten bytes, and file offers use a separate request.
                        if bytes > 10 {
                            let mut mailbox = worker_mailbox.lock().unwrap();
                            if mailbox.received_image_bytes != bytes {
                                mailbox.received_image_bytes = bytes;
                                ctx.request_repaint();
                            }
                        }
                    };
                    let progress = images.then_some(&report as &dyn Fn(u64));
                    let output = exchange(&host, &pull, None, max_png, &worker_stopped, progress);
                    if std::mem::take(&mut worker_mailbox.lock().unwrap().received_image_bytes) != 0 {
                        ctx.request_repaint();
                    }
                    output.and_then(|output| {
                        if !output.status.success() || String::from_utf8_lossy(&output.stderr).contains("Can't open display") {
                            return Err("Could not access the VNC X11 clipboard. SSH must use the VNC desktop user.".to_owned());
                        }
                        let file_output = if images && receive_files {
                            let command = format!(
                                "{prefix}{}",
                                pull_command(&xclip, max_png + 1, "", false, true),
                            );
                            Some(exchange(&host, &command, None, max_png, &worker_stopped, None)?)
                        } else {
                            None
                        };
                        let files = file_output.as_ref().unwrap_or(&output).stdout.strip_prefix(b"files\n");
                        let paths = files
                            .filter(|bytes| bytes.len() <= super::vnc::CLIPBOARD_LIMIT)
                            .and_then(|bytes| std::str::from_utf8(bytes).ok())
                            .map(super::vnc::remote_file_uri_paths)
                            .unwrap_or_default();
                        if paths != last_files {
                            last_files.clone_from(&paths);
                            worker_mailbox.lock().unwrap().files = Some(paths);
                            ctx.request_repaint();
                        }
                        if !images && files.is_some() {
                            previous = None;
                            return Ok(());
                        }
                        if output.stdout == b"unchanged\n" {
                            return Ok(());
                        }
                        if output.stdout.is_empty() {
                            previous = None;
                            return Ok(());
                        }
                        let digest = Sha256::digest(&output.stdout);
                        if previous != Some(digest) {
                            let image = decode_clipboard_image(&output.stdout, limit)?;
                            previous = Some(digest);
                            worker_mailbox.lock().unwrap().incoming = Some(image);
                            ctx.request_repaint();
                        }
                        Ok(())
                    })
                } else {
                    Ok(())
                };
                if let Err(error) = result {
                    if let Some(image) = outgoing {
                        poll_before_retry = true;
                        worker_mailbox.lock().unwrap().outgoing.get_or_insert(image);
                    }
                    if !worker_stopped.load(Ordering::Acquire)
                        && last_error.as_ref() != Some(&error)
                    {
                        last_error = Some(error.clone());
                        worker_mailbox.lock().unwrap().notice = Some(error);
                        ctx.request_repaint();
                    }
                } else {
                    last_error = None;
                }
                thread::park_timeout(Duration::from_secs(1));
            }
        });
        Ok(Self { mailbox, stopped, worker: worker.thread().clone() })
    }

    pub(super) fn send(&self, image: ClipboardImage) {
        self.mailbox.lock().unwrap().outgoing = Some(image);
        self.worker.unpark();
    }

    pub(super) fn image_progress(&self) -> (bool, u64) {
        let mailbox = self.mailbox.lock().unwrap();
        (mailbox.sending_image, mailbox.received_image_bytes)
    }

    pub(super) fn receive(&self) -> Option<ClipboardImage> {
        self.mailbox.lock().unwrap().incoming.take()
    }

    pub(super) fn take_files(&self) -> Option<Vec<String>> {
        self.mailbox.lock().unwrap().files.take()
    }

    pub(super) fn request_photo(&self, revision: u64, path: String) {
        self.mailbox.lock().unwrap().remote_photo = Some((revision, path));
        self.worker.unpark();
    }

    pub(super) fn photo_result(&self) -> Option<(u64, Result<ClipboardImage, String>)> {
        self.mailbox.lock().unwrap().photo_result.take()
    }

    pub(super) fn notice(&self) -> Option<String> {
        self.mailbox.lock().unwrap().notice.take()
    }
}

impl Drop for VncClipboard {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.worker.unpark();
    }
}

fn pull_command(xclip: &str, max_bytes: usize, previous_hash: &str, images: bool, files: bool) -> String {
    let file_limit = super::vnc::CLIPBOARD_LIMIT + 1;
    format!(
        r#"targets=$({xclip} -target TARGETS -out)
case "$targets" in
    *text/uri-list*) file_target=text/uri-list ;;
    *x-special/gnome-copied-files*) file_target=x-special/gnome-copied-files ;;
    *) file_target= ;;
esac
case "$targets" in
    *image/png*) target=image/png ;;
    *image/jpeg*) target=image/jpeg ;;
    *image/bmp*) target=image/bmp ;;
    *image/x-bmp*) target=image/x-bmp ;;
    *) target= ;;
esac
if [ '{files}' = true ] && [ -n "$file_target" ] && {{ [ '{images}' != true ] || [ -z "$target" ]; }}; then
    printf 'files\n'
    {xclip} -target "$file_target" -out | head -c {file_limit}
    exit 0
fi
[ '{images}' = true ] && [ -n "$target" ] || exit 0
if [ -n '{previous_hash}' ] && command -v sha256sum >/dev/null 2>&1; then
    hash=$({xclip} -target "$target" -out | head -c {max_bytes} | sha256sum)
    if [ "${{hash%% *}}" = '{previous_hash}' ]; then
        printf 'unchanged\n'
        exit 0
    fi
fi
{xclip} -target "$target" -out | head -c {max_bytes}"#
    )
}

fn exchange(
    host: &SshRemoteHost,
    script: &str,
    input: Option<&[u8]>,
    limit: usize,
    stopped: &AtomicBool,
    progress: Option<&dyn Fn(u64)>,
) -> Result<std::process::Output, String> {
    let script = format!("sh -c {}", crate::remote::shell_quote(script));
    let output = crate::remote::ssh_clipboard_output(
        crate::remote::build_ssh_command(host, &script),
        Duration::from_secs(if input.is_some() || progress.is_some() { 60 } else { 8 }),
        stopped,
        input,
        limit,
        progress,
    )
    .map_err(|error| format!("VNC image clipboard: {error}"))?;
    if output.status.code() == Some(125) {
        return Err("The configured xrdp X11 display is not owned by the SSH user.".into());
    }
    if output.status.code() == Some(127) {
        return Err("Install xclip on the remote PC to sync clipboard images over SSH.".to_owned());
    }
    Ok(output)
}

pub(super) fn encode_png(image: &ClipboardImage, limit: usize, max_png: usize) -> Result<Vec<u8>, String> {
    validate_image(image.width, image.height, image.rgba.len(), limit)?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &image.rgba,
            image.width as u32,
            image.height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| error.to_string())?;
    if png.len() > max_png {
        return Err("The copied image exceeds the configured size limit.".to_owned());
    }
    Ok(png)
}

fn decode_clipboard_image(bytes: &[u8], limit: usize) -> Result<ClipboardImage, String> {
    if bytes.starts_with(b"BM") {
        let dib = bytes.get(14..).ok_or("The copied BMP header is incomplete.")?;
        return super::clipboard_image::decode_dib_with_limit(dib, limit).map_err(str::to_owned);
    }
    let format = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        image::ImageFormat::Jpeg
    } else {
        image::ImageFormat::Png
    };
    super::clipboard_image::decode_photo(bytes, format, limit)
}

fn read_remote_photo(
    host: &SshRemoteHost, path: &str, limit: usize, stopped: &AtomicBool,
) -> Result<ClipboardImage, String> {
    let format = super::clipboard_image::photo_format(std::path::Path::new(path))
        .ok_or("The copied file is not a PNG or JPEG.")?;
    let path = crate::remote::shell_quote(path);
    let script = format!("test -f {path} && head -c {} -- {path}", limit + 1);
    let output = exchange(host, &script, None, limit, stopped, None)?;
    if !output.status.success() {
        return Err("Could not read the copied photo on the VNC host.".into());
    }
    super::clipboard_image::decode_photo(&output.stdout, format, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_image_mime_when_files_are_also_offered() {
        let script = pull_command("xclip", 4096, "", true, true);
        assert!(script.contains("image/bmp"));
        assert!(script.contains("[ -z \"$target\" ]"));
    }

    #[test]
    fn decodes_jpeg_clipboard_payload() {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&[127; 12], 2, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        let decoded = decode_clipboard_image(&jpeg, 1024).unwrap();
        assert_eq!((decoded.width, decoded.height, decoded.rgba.len()), (2, 2, 16));
    }

    #[test]
    fn png_roundtrip_and_decoded_size_limit() {
        let image = ClipboardImage {
            width: 8,
            height: 8,
            rgba: vec![127; 256],
        };
        let png = encode_png(&image, 1024, 1024).unwrap();
        assert_eq!(decode_clipboard_image(&png, 1024).unwrap(), image);
        assert!(decode_clipboard_image(&png, 128).is_err());
    }
}
