use std::{
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use super::clipboard_image::{validate_image, ClipboardImage};

pub(crate) struct ClipboardSync {
    focused: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    remote: Arc<Mutex<Option<PendingClipboard>>>,
    pending_local: Arc<Mutex<Option<PendingClipboard>>>,
    pending_files: Arc<Mutex<Option<Vec<PathBuf>>>>,
    notice: Arc<Mutex<Option<&'static str>>>,
}

pub(crate) enum PendingClipboard {
    Text(String),
    Image(ClipboardImage),
}

enum ClipboardFingerprint {
    Text(String),
    Image(u64),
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
    pub(crate) fn start(ctx: egui::Context, read_local: bool, max_image_bytes: usize) -> Self {
        let focused = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let remote = Arc::new(Mutex::new(None::<PendingClipboard>));
        let pending_local = Arc::new(Mutex::new(None::<PendingClipboard>));
        let notice = Arc::new(Mutex::new(None));
        let pending_files = Arc::new(Mutex::new(None));
        let worker_files = pending_files.clone();
        let (worker_focus, worker_stopped) = (focused.clone(), stopped.clone());
        let (worker_remote, worker_pending_local, worker_notice) =
            (remote.clone(), pending_local.clone(), notice.clone());

        thread::spawn(move || {
            let mut clipboard = None;
            let mut last_clipboard = None;
            let mut last_files = Vec::new();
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
                        thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                    init_notice_sent = false;
                }
                if worker_focus.load(Ordering::Acquire) {
                    let Some(clipboard) = clipboard.as_mut() else {
                        continue;
                    };
                    let remote = worker_remote.lock().unwrap().take();
                    if let Some(remote) = remote {
                        match remote {
                            PendingClipboard::Text(text) => {
                                if clipboard.set_text(text.clone()).is_ok() {
                                    last_clipboard = Some(ClipboardFingerprint::Text(text));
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
                                        *pending = Some(PendingClipboard::Text(text));
                                    }
                                }
                            }
                            PendingClipboard::Image(image) => {
                                let fingerprint = image_fingerprint(
                                    image.width,
                                    image.height,
                                    &image.rgba,
                                );
                                if clipboard
                                    .set_image(arboard::ImageData {
                                        width: image.width,
                                        height: image.height,
                                        bytes: image.rgba.clone().into(),
                                    })
                                    .is_ok()
                                {
                                    last_clipboard = Some(ClipboardFingerprint::Image(fingerprint));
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
                                        *pending = Some(PendingClipboard::Image(image));
                                    }
                                }
                            }
                        }
                    }
                    if read_local {
                        let files = clipboard.get().file_list().unwrap_or_default();
                        let files = bounded_file_list(files);
                        if files != last_files {
                            last_files.clone_from(&files);
                            if !files.is_empty() {
                                last_clipboard = None;
                                worker_pending_local.lock().unwrap().take();
                            }
                            *worker_files.lock().unwrap() = Some(files);
                            ctx.request_repaint();
                        }
                        if !last_files.is_empty() {
                            thread::sleep(Duration::from_millis(200));
                            continue;
                        }
                        let local_text = clipboard.get_text();
                        let local_image = if should_read_image(local_text.as_deref().ok()) {
                            clipboard.get_image().ok()
                        } else {
                            None
                        };
                        if let Some(image) = local_image {
                            if validate_image(
                                image.width,
                                image.height,
                                image.bytes.len(),
                                max_image_bytes,
                            )
                            .is_ok()
                            {
                                let image = ClipboardImage {
                                    width: image.width,
                                    height: image.height,
                                    rgba: image.bytes.to_vec(),
                                };
                                let fingerprint = image_fingerprint(
                                    image.width,
                                    image.height,
                                    &image.rgba,
                                );
                                if !matches!(&last_clipboard, Some(ClipboardFingerprint::Image(previous)) if *previous == fingerprint)
                                {
                                    last_clipboard = Some(ClipboardFingerprint::Image(fingerprint));
                                    queue_latest(
                                        &worker_pending_local,
                                        PendingClipboard::Image(image),
                                    );
                                    ctx.request_repaint();
                                }
                            }
                        } else if let Ok(text) = local_text {
                            if should_forward(&text, &mut last_clipboard) {
                                queue_latest(&worker_pending_local, PendingClipboard::Text(text));
                                ctx.request_repaint();
                            }
                        }
                    }
                }
                thread::sleep(Duration::from_millis(200));
            }
        });

        Self {
            focused,
            stopped,
            remote,
            pending_local,
            pending_files,
            notice,
        }
    }

    pub(crate) fn set_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Release);
    }

    pub(crate) fn set_remote_text(&self, text: String) {
        queue_latest(&self.remote, PendingClipboard::Text(text));
    }

    pub(crate) fn set_remote_image(&self, image: ClipboardImage) {
        queue_latest(&self.remote, PendingClipboard::Image(image));
    }

    pub(crate) fn take_pending_files(&self) -> Option<Vec<PathBuf>> {
        self.pending_files.lock().unwrap().take()
    }

    pub(crate) fn take_pending(&self) -> Option<PendingClipboard> {
        self.pending_local.lock().unwrap().take()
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
    #[cfg(target_os = "linux")]
    for path in &mut files {
        use std::os::unix::ffi::OsStrExt;

        // Some URI lists leave a CR from the line ending in the decoded path.
        if let Some(bytes) = path.as_os_str().as_bytes().strip_suffix(b"\r") {
            let corrected = std::path::Path::new(std::ffi::OsStr::from_bytes(bytes));
            if matches!(path.try_exists(), Ok(false)) && corrected.exists()
            {
                *path = corrected.to_owned();
            }
        }
    }
    files
}

fn image_fingerprint(width: usize, height: usize, bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    width.hash(&mut hasher);
    height.hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl Drop for ClipboardSync {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

fn should_forward(text: &str, last_clipboard: &mut Option<ClipboardFingerprint>) -> bool {
    if text.len() > super::vnc::CLIPBOARD_LIMIT
        || matches!(last_clipboard, Some(ClipboardFingerprint::Text(previous)) if previous == text)
    {
        return false;
    }
    *last_clipboard = Some(ClipboardFingerprint::Text(text.to_owned()));
    true
}

fn should_read_image(text: Option<&str>) -> bool {
    text.is_none_or(str::is_empty)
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
        last = Some(super::ClipboardFingerprint::Image(1));
        assert!(should_forward("local", &mut last));
        assert!(!should_forward(
            &"x".repeat(super::super::vnc::CLIPBOARD_LIMIT + 1),
            &mut last
        ));
    }

    #[test]
    fn checks_image_fallback_for_empty_or_unavailable_text() {
        assert!(super::should_read_image(None));
        assert!(super::should_read_image(Some("")));
        assert!(!super::should_read_image(Some("text")));
    }

    #[test]
    fn image_fingerprint_includes_dimensions() {
        let pixels = [0, 1, 2, 3, 4, 5, 6, 7];
        assert_ne!(
            super::image_fingerprint(1, 2, &pixels),
            super::image_fingerprint(2, 1, &pixels)
        );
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
            }),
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
