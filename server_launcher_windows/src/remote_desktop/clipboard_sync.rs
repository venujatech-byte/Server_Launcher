use std::{
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use super::clipboard_image::{validate_image, ClipboardImage, ImageSample, ImageSendEpoch, ImageSendGate};

type RemoteClipboard = (Instant, PendingClipboard);

pub(crate) struct ClipboardSync {
    send_images: Arc<ImageSendGate>,
    resend_image: Arc<AtomicBool>,
    focused: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    worker: thread::Thread,
    remote: Arc<Mutex<Option<RemoteClipboard>>>,
    image_written: Arc<Mutex<Option<(Instant, Instant)>>>,
    pending_local: Arc<Mutex<Option<PendingClipboard>>>,
    pending_files: Arc<Mutex<Option<Vec<PathBuf>>>>,
    notice: Arc<Mutex<Option<&'static str>>>,
}

pub(crate) enum PendingClipboard {
    Text(String),
    Image(ClipboardImage, Option<ImageSendEpoch>),
}

fn queue_latest(slot: &Mutex<Option<PendingClipboard>>, value: PendingClipboard) {
    *slot.lock().unwrap() = Some(value);
}

fn take_notice(slot: &Mutex<Option<&'static str>>) -> Option<&'static str> {
    slot.lock().unwrap().take()
}

fn report_notice(slot: &Mutex<Option<&'static str>>, notice: &'static str) {
    *slot.lock().unwrap() = Some(notice);
}

impl ClipboardSync {
    pub(crate) fn start(
        ctx: egui::Context,
        read_local: bool,
        max_image_bytes: usize,
        send_images: Arc<ImageSendGate>,
    ) -> Self {
        let focused = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let remote = Arc::new(Mutex::new(None::<RemoteClipboard>));
        let image_written = Arc::new(Mutex::new(None));
        let worker_image_written = image_written.clone();
        let pending_local = Arc::new(Mutex::new(None::<PendingClipboard>));
        let notice = Arc::new(Mutex::new(None));
        let pending_files = Arc::new(Mutex::new(None));
        let worker_files = pending_files.clone();
        let (worker_focus, worker_stopped) = (focused.clone(), stopped.clone());
        let (worker_remote, worker_pending_local, worker_notice) =
            (remote.clone(), pending_local.clone(), notice.clone());

        let worker_send_images = send_images.clone();
        let resend_image = Arc::new(AtomicBool::new(false));
        let worker_resend_image = resend_image.clone();

        let worker = thread::spawn(move || {
            let mut clipboard = None;
            let mut last_clipboard = None;
            let mut last_image = None;
            let mut image_error_reported = false;
            let mut last_files = Vec::new();
            let mut last_file_image_epoch = None;
            let mut init_notice_sent = false;
            let mut remote_write_failed = false;
            while !worker_stopped.load(Ordering::Acquire) {
                if clipboard.is_none() {
                    clipboard = arboard::Clipboard::new().ok();
                    if clipboard.is_none() {
                        if !init_notice_sent {
                            report_notice(
                                &worker_notice,
                                "This device's clipboard is unavailable; retrying.",
                            );
                            ctx.request_repaint();
                            init_notice_sent = true;
                        }
                        thread::park_timeout(Duration::from_secs(1));
                        continue;
                    }
                    init_notice_sent = false;
                }
                if worker_focus.load(Ordering::Acquire) {
                    let Some(clipboard) = clipboard.as_mut() else {
                        continue;
                    };
                    let image_epoch = worker_send_images.enabled_epoch();
                    let image_files = image_epoch.is_some();
                    let resend = image_files && worker_resend_image.swap(false, Ordering::AcqRel);
                    if resend { last_image = None; last_file_image_epoch = None; }
                    let mut remote = worker_remote.lock().unwrap().take();
                    // A copy made on the host takes priority over a queued remote update.
                    let local_image = if read_local && image_files && remote.is_some() {
                        let result = read_image(clipboard, max_image_bytes);
                        if matches!(&result, Ok(Some(image)) if last_image.map(ImageSample::fingerprint) != Some(image_fingerprint(image))) {
                            remote = None;
                        }
                        remote.is_none().then_some(result)
                    } else {
                        None
                    };
                    if let Some((offered, remote)) = remote {
                        match remote {
                            PendingClipboard::Text(text) => {
                                if clipboard.set_text(text.clone()).is_ok() {
                                    last_clipboard = Some(text);
                                    remote_write_failed = false;
                                    report_notice(
                                        &worker_notice,
                                        "Remote clipboard copied to this device.",
                                    );
                                    ctx.request_repaint();
                                } else {
                                    if !remote_write_failed {
                                        report_notice(
                                            &worker_notice,
                                            "Could not write the remote clipboard here; retrying.",
                                        );
                                        ctx.request_repaint();
                                    }
                                    remote_write_failed = true;
                                    let mut pending = worker_remote.lock().unwrap();
                                    if pending.is_none() {
                                        *pending = Some((offered, PendingClipboard::Text(text)));
                                    }
                                }
                            }
                            PendingClipboard::Image(image, _) => {
                                #[cfg(not(windows))]
                                let written = clipboard
                                    .set_image(arboard::ImageData {
                                        width: image.width,
                                        height: image.height,
                                        bytes: image.rgba.clone().into(),
                                    })
                                    .is_ok();
                                #[cfg(windows)]
                                let written = write_windows_image(&image, None).is_ok();
                                if written {
                                    *worker_image_written.lock().unwrap() = Some((offered, Instant::now()));
                                    last_image = Some(ImageSample::Remote(image_fingerprint(&image)));
                                    last_clipboard = None;
                                    remote_write_failed = false;
                                    report_notice(
                                        &worker_notice,
                                        "Remote clipboard image copied to this device.",
                                    );
                                    ctx.request_repaint();
                                } else {
                                    if !remote_write_failed {
                                        report_notice(
                                            &worker_notice,
                                            "Could not write the remote image clipboard here; retrying.",
                                        );
                                        ctx.request_repaint();
                                    }
                                    remote_write_failed = true;
                                    let mut pending = worker_remote.lock().unwrap();
                                    if pending.is_none() {
                                        *pending = Some((offered, PendingClipboard::Image(image, None)));
                                    }
                                }
                            }
                        }
                    }
                    if read_local {

                        if let Some(epoch) = image_epoch {
                            match local_image.unwrap_or_else(|| read_image(clipboard, max_image_bytes)) {
                                Ok(Some(image)) => {
                                    image_error_reported = false;
                                    let fingerprint = image_fingerprint(&image);
                                    if last_image.is_none_or(|sample| !sample.duplicates(fingerprint, epoch)) {
                                        last_image = Some(ImageSample::Local(fingerprint, epoch));
                                        queue_latest(&worker_pending_local, PendingClipboard::Image(image, Some(epoch)));
                                        ctx.request_repaint();
                                    }
                                    last_clipboard = None;
                                    if !last_files.is_empty() {
                                        last_files.clear();
                                        *worker_files.lock().unwrap() = Some(Vec::new());
                                        ctx.request_repaint();
                                    }
                                    thread::park_timeout(Duration::from_millis(200));
                                    continue;
                                }
                                Ok(None) => {
                                    image_error_reported = false;
                                    last_image = None;
                                }
                                Err(error) if error == "The Windows clipboard is busy." => {
                                    thread::park_timeout(Duration::from_millis(200));
                                    continue;
                                }
                                Err(_) => {
                                    if !image_error_reported {
                                        report_notice(&worker_notice, "Could not read the copied image. Check its format and the clipboard image size limit.");
                                        ctx.request_repaint();
                                        image_error_reported = true;
                                    }
                                }
                            }
                        } else if matches!(last_image, Some(ImageSample::Local(..))) {
                            last_image = None;
                        }
                        let files = bounded_file_list(clipboard.get().file_list().unwrap_or_default());
                        if files != last_files || image_epoch != last_file_image_epoch {
                            last_files.clone_from(&files);
                            last_file_image_epoch = image_epoch;
                            if !files.is_empty() {
                                last_clipboard = None;
                                worker_pending_local.lock().unwrap().take();
                            }
                            let photo = image_epoch.and_then(|epoch| {
                                let [path] = files.as_slice() else { return None };
                                read_photo_file(path, max_image_bytes).map(|image| (image, epoch))
                            });
                            if let Some((photo, epoch)) = photo {
                                last_image = Some(ImageSample::Local(image_fingerprint(&photo), epoch));
                                queue_latest(&worker_pending_local, PendingClipboard::Image(photo, Some(epoch)));
                            }
                            *worker_files.lock().unwrap() = Some(files);
                            ctx.request_repaint();
                        }
                        if !last_files.is_empty() {
                            thread::park_timeout(Duration::from_millis(200));
                            continue;
                        }
                        if let Ok(text) = clipboard.get_text() {
                            if !text.is_empty() && should_forward(&text, &mut last_clipboard) {
                                last_image = None;
                                queue_latest(&worker_pending_local, PendingClipboard::Text(text));
                                ctx.request_repaint();
                            }
                        }
                    }
                }
                thread::park_timeout(Duration::from_millis(200));
            }
        });

        Self {
            send_images,
            resend_image,
            focused,
            stopped,
            worker: worker.thread().clone(),
            remote,
            image_written,
            pending_local,
            pending_files,
            notice,
        }
    }

    pub(crate) fn resend_local_image(&self) {
        self.resend_image.store(true, Ordering::Release);
        self.worker.unpark();
    }

    pub(crate) fn set_send_images(&self, enabled: bool) {
        if self.send_images.set_enabled(enabled) && enabled {
            self.worker.unpark();
        }
    }

    pub(crate) fn set_focused(&self, focused: bool) {
        if self.focused.swap(focused, Ordering::AcqRel) != focused && focused {
            self.worker.unpark();
        }
    }

    pub(crate) fn set_remote_text(&self, text: String) {
        *self.remote.lock().unwrap() = Some((Instant::now(), PendingClipboard::Text(text)));
    }

    pub(crate) fn set_remote_image(&self, image: ClipboardImage) {
        *self.remote.lock().unwrap() = Some((Instant::now(), PendingClipboard::Image(image, None)));
    }

    pub(crate) fn discard_remote_image(&self) {
        let mut pending = self.remote.lock().unwrap();
        if matches!(*pending, Some((_, PendingClipboard::Image(..)))) {
            pending.take();
        }
    }

    pub(crate) fn take_pending_files(&self) -> Option<Vec<PathBuf>> {
        self.pending_files.lock().unwrap().take()
    }

    pub(crate) fn take_pending(&self) -> Option<PendingClipboard> {
        self.pending_local.lock().unwrap().take()
    }

    pub(crate) fn take_image_written(&self) -> Option<(Instant, Instant)> {
        self.image_written.lock().unwrap().take()
    }

    pub(crate) fn take_notice(&self) -> Option<&'static str> {
        take_notice(&self.notice)
    }
}

fn bounded_file_list(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    if files.len() > 256 {
        files.clear();
    }
    files.retain(|path| path.is_absolute());
    files
}

impl Drop for ClipboardSync {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.worker.unpark();
    }
}

fn should_forward(text: &str, last_clipboard: &mut Option<String>) -> bool {
    if text.len() > super::vnc::CLIPBOARD_LIMIT
        || matches!(last_clipboard, Some(previous) if previous == text)
    {
        return false;
    }
    *last_clipboard = Some(text.to_owned());
    true
}

fn image_fingerprint(image: &ClipboardImage) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image.width.hash(&mut hasher);
    image.height.hash(&mut hasher);
    image.rgba.hash(&mut hasher);
    hasher.finish()
}

fn read_photo_file(path: &std::path::Path, limit: usize) -> Option<ClipboardImage> {
    use std::io::Read;
    let format = super::clipboard_image::photo_format(path)?;
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > limit {
        return None;
    }
    super::clipboard_image::decode_photo(&bytes, format, limit).ok()
}

fn read_image(clipboard: &mut arboard::Clipboard, limit: usize) -> Result<Option<ClipboardImage>, String> {
    let image = match clipboard.get_image() {
        Ok(image) => image,
        #[cfg(windows)]
        Err(_) => {
            return read_windows_dib(limit);
        }
        #[cfg(not(windows))]
        Err(arboard::Error::ContentNotAvailable) => return Ok(None),
        #[cfg(not(windows))]
        Err(error) => return Err(format!("Could not read the copied image: {error}")),
    };
    validate_image(image.width, image.height, image.bytes.len(), limit)?;
    Ok(Some(ClipboardImage {
        width: image.width,
        height: image.height,
        rgba: image.bytes.into_owned(),
    }))
}

#[cfg(windows)]
pub(super) fn write_windows_image(
    image: &ClipboardImage,
    saved_path: Option<&std::path::Path>,
) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData},
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        },
        UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
    };
    use std::{io, ptr};

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const CF_HDROP: u32 = 15;
    let limit = super::clipboard_image::MAX_BYTES;
    let dib = super::clipboard_image::encode_dib_with_limit(image, limit)?;
    let file = saved_path.map(screenshot_file_drop).transpose().map_err(|error| error.to_string())?;
    let png_format = unsafe { RegisterClipboardFormatW(windows_sys::w!("PNG")) };
    let mut formats = Vec::with_capacity(4);
    if png_format != 0 {
        let png = match saved_path {
            Some(path) => std::fs::read(path).ok(),
            None => super::vnc_clipboard::encode_png(image, limit, limit + 1024 * 1024).ok(),
        };
        if let Some(png) = png {
            formats.push((png_format, png));
        }
    }
    if image.rgba.chunks_exact(4).any(|pixel| pixel[3] != 255) {
        let dibv5 = super::clipboard_image::encode_dibv5_with_limit(image, limit)?;
        formats.push((CF_DIBV5, dibv5));
    }
    formats.push((CF_DIB, dib));
    if let Some(file) = file {
        formats.push((CF_HDROP, file));
    }
    // The worker owns this HWND even if the user switches to the paste destination during PNG encoding.
    unsafe {
        let owner = CreateWindowExW(0, windows_sys::w!("STATIC"), ptr::null(), 0, 0, 0, 0, 0,
            HWND_MESSAGE, ptr::null_mut(), ptr::null_mut(), ptr::null());
        if owner.is_null() {
            return Err(io::Error::last_os_error().to_string());
        }
        let result = (|| {
            for attempt in 0..10 {
                if OpenClipboard(owner) != 0 {
                    break;
                }
                if attempt == 9 {
                    return Err(io::Error::last_os_error());
                }
                thread::sleep(Duration::from_millis(25));
            }
            let result = (|| {
                if EmptyClipboard() == 0 {
                    return Err(io::Error::last_os_error());
                }
                for (format, bytes) in formats {
                    let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
                    if handle.is_null() {
                        return Err(io::Error::last_os_error());
                    }
                    let data = GlobalLock(handle).cast::<u8>();
                    if !data.is_null() {
                        ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
                        GlobalUnlock(handle);
                        if !SetClipboardData(format, handle).is_null() {
                            continue; // Windows now owns this block.
                        }
                    }
                    let error = io::Error::last_os_error();
                    GlobalFree(handle);
                    return Err(error);
                }
                Ok(())
            })();
            CloseClipboard();
            result
        })();
        DestroyWindow(owner);
        result.map_err(|error| error.to_string())
    }
}

#[cfg(windows)]
fn screenshot_file_drop(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    // DROPFILES followed by a double-NUL-terminated list of UTF-16 paths.
    let mut bytes = vec![0; 20];
    bytes[..4].copy_from_slice(&20_u32.to_le_bytes());
    bytes[16] = 1;
    for unit in std::path::absolute(path)?.as_os_str().encode_wide().chain([0, 0]) {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(bytes)
}
#[cfg(windows)]
fn read_windows_dib(limit: usize) -> Result<Option<ClipboardImage>, String> {
    use windows_sys::Win32::System::{
        DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    };

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    // Windows owns the handles and their storage while the clipboard is open.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("The Windows clipboard is busy.".into());
        }
        let mut result = Ok(None);
        for format in [CF_DIBV5, CF_DIB] {
            if IsClipboardFormatAvailable(format) == 0 {
                continue;
            }
            let handle = GetClipboardData(format);
            if handle.is_null() {
                continue;
            }
            let len = GlobalSize(handle);
            if len > limit {
                result = Err("The copied image exceeds the configured size limit.".into());
                continue;
            }
            let data = GlobalLock(handle).cast::<u8>();
            if data.is_null() {
                continue;
            }
            result = super::clipboard_image::decode_dib_with_limit(
                std::slice::from_raw_parts(data, len), limit,
            ).map(Some).map_err(str::to_owned);
            GlobalUnlock(handle);
            if result.is_ok() {
                break;
            }
        }
        CloseClipboard();
        result
    }
}
#[cfg(test)]
mod tests {
    use super::{queue_latest, report_notice, should_forward, take_notice, PendingClipboard};
    use std::sync::Mutex;

    #[test]
    fn clipboard_upload_accepts_only_bounded_absolute_paths() {
        let absolute = std::env::current_dir().unwrap().join("file.txt");
        let relative = std::path::PathBuf::from("relative.txt");
        assert_eq!(super::bounded_file_list(vec![relative, absolute.clone()]), [absolute.clone()]);
        assert!(super::bounded_file_list(vec![absolute; 257]).is_empty());
    }

    #[test]
    fn forwards_changes_once_and_respects_transfer_limit() {
        let mut last = None;
        assert!(should_forward("local", &mut last));
        assert!(!should_forward("local", &mut last));
        last = None;
        assert!(should_forward("local", &mut last));
        assert!(!should_forward(
            &"x".repeat(super::super::vnc::CLIPBOARD_LIMIT + 1),
            &mut last
        ));
    }

    #[test]
    fn latest_clipboard_kind_replaces_an_older_pending_value() {
        let slot = Mutex::new(None);
        queue_latest(
            &slot,
            PendingClipboard::Image(super::ClipboardImage {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 255],
            }, None),
        );
        queue_latest(&slot, PendingClipboard::Text("new text".into()));

        assert!(matches!(
            slot.into_inner().unwrap(),
            Some(PendingClipboard::Text(text)) if text == "new text"
        ));
    }

    #[test]
    fn clipboard_notice_is_consumed_once() {
        let slot = Mutex::new(None);
        report_notice(&slot, "clipboard unavailable");
        assert_eq!(take_notice(&slot), Some("clipboard unavailable"));
        assert_eq!(take_notice(&slot), None);
    }
}
