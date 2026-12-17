use super::{ClipboardImage, ClipboardSync, PendingClipboard};
use image::{codecs::png::PngEncoder, ImageEncoder};
use std::{
    io::Write,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const LIMIT: usize = 1024 * 1024;

struct SelectionOwner(Child);

impl Drop for SelectionOwner {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[track_caller]
fn wait_for<T>(mut probe: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(
            Instant::now() < end,
            "disposable clipboard fixture timed out"
        );
        thread::sleep(Duration::from_millis(40));
    }
}

fn selection_image() -> Option<ClipboardImage> {
    let output = Command::new("timeout")
        .args([
            "2s",
            "xclip",
            "-selection",
            "clipboard",
            "-target",
            "image/png",
            "-out",
        ])
        .output()
        .expect("timeout and xclip must be available");
    output.status.success().then(|| {
        super::super::clipboard_image::decode_photo(&output.stdout, image::ImageFormat::Png, LIMIT)
            .expect("independent X11 client received PNG")
    })
}

#[test]
#[ignore = "requires an authenticated disposable Xvfb display; never run on a real desktop"]
fn transfers_synthetic_image_between_native_worker_and_independent_x11_client() {
    let display = std::env::var("DISPLAY").expect("use xvfb-run");
    assert!(display
        .strip_prefix(':')
        .is_some_and(|id| { !id.is_empty() && id.bytes().all(|ch| ch.is_ascii_digit()) }));
    assert_eq!(
        std::env::var("SL_RD_DISPOSABLE_X11").as_deref(),
        Ok(display.as_str())
    );
    let authority = std::env::var_os("XAUTHORITY").expect("use xvfb-run with private auth");
    assert!(std::path::Path::new(&authority).is_file());
    assert!(std::env::var_os("WAYLAND_DISPLAY").is_none());
    assert!(std::env::var_os("WAYLAND_SOCKET").is_none());

    let sample = |second| ClipboardImage {
        width: 2,
        height: 2,
        rgba: vec![
            220, 5, 42, 255, 7, second, 19, 128, 11, 91, 3, 45, 8, 1, 11, 255,
        ],
    };
    let host_image = sample(37);
    let remote_image = sample(71);
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&host_image.rgba, 2, 2, image::ExtendedColorType::Rgba8)
        .unwrap();
    let mut owner = SelectionOwner(
        Command::new("xclip")
            .args([
                "-quiet",
                "-selection",
                "clipboard",
                "-target",
                "image/png",
                "-in",
            ])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start independent test clipboard owner"),
    );
    owner.0.stdin.take().unwrap().write_all(&png).unwrap();
    assert_eq!(wait_for(selection_image), host_image);

    let mut sync = ClipboardSync::start(egui::Context::default(), true, LIMIT, Default::default());
    sync.observe_rdp_session(Instant::now());
    sync.set_send_images(true);
    // The peer updated its clipboard while we were out of focus. An unseen
    // local copy must be offered first, not overwritten on the first poll.
    sync.set_remote_image(remote_image.clone());
    sync.set_focused(true);
    let next_offer = |sync: &ClipboardSync| {
        wait_for(|| match sync.take_pending() {
            Some(PendingClipboard::Image(image, Some(epoch))) => Some((image, epoch)),
            _ => None,
        })
    };
    let (outbound, old_epoch) = next_offer(&sync);
    assert_eq!(outbound, host_image);
    assert!(sync.take_image_written().is_none());
    assert_eq!(wait_for(selection_image), host_image);

    // The local image hasn't changed, but the new CLIPRDR endpoint has never
    // seen the old offer. A stale queued write must not replace that image.
    sync.set_focused(false);
    sync.set_remote_image(remote_image.clone());
    let reconnected = Instant::now();
    sync.observe_rdp_session(reconnected);
    sync.set_focused(true);
    let (fresh, epoch) = next_offer(&sync);
    assert_eq!(fresh, host_image);
    assert_ne!(epoch, old_epoch);
    sync.observe_rdp_session(reconnected);
    thread::sleep(Duration::from_millis(420));
    assert!(sync.take_pending().is_none());
    assert!(sync.take_image_written().is_none());
    assert_eq!(wait_for(selection_image), host_image);
    sync.resend_local_image();
    assert_eq!(next_offer(&sync), (host_image, epoch));

    let offered = Instant::now();
    sync.set_remote_image(remote_image.clone());
    let (queued, written) = wait_for(|| sync.take_image_written());
    assert!(offered <= queued && queued <= written && written <= Instant::now());
    assert_eq!(wait_for(selection_image), remote_image);
    assert!(sync.take_image_written().is_none());
    sync.observe_rdp_session(Instant::now());
    thread::sleep(Duration::from_millis(420)); // Two complete worker polls.
    assert!(
        sync.take_pending().is_none(),
        "incoming image must not echo back"
    );
}
