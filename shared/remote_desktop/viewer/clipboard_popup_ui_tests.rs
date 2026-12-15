// Render the exact popup with synthetic observations and real egui paint.

use super::super::rdp_clipboard::ImageActivity;
use super::transfer_icon;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

struct FixtureSync(Instant);
impl FixtureSync {
    fn image_pending_since(&self) -> Option<Instant> {
        Some(self.0)
    }
}

struct FixtureBridge(bool, Option<u64>, Option<Instant>);
impl FixtureBridge {
    fn image_progress(&self) -> (bool, Option<u64>, Option<Instant>) {
        (self.0, self.1, self.2)
    }
}

#[derive(Default)]
struct FixtureConnection {
    clipboard_image_activity: ImageActivity,
}

struct Viewer {
    send_clipboard_images: bool,
    send_clipboard: bool,
    receive_clipboard: bool,
    view_only: bool,
    connection: Option<Mutex<FixtureConnection>>,
    vnc_clipboard: Option<(Instant, FixtureBridge)>,
    clipboard_sync: Option<FixtureSync>,
    clipboard_image_written: Option<(Instant, Instant)>,
}

impl Viewer {
    fn set_activity(&self, activity: ImageActivity) {
        self.connection
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .clipboard_image_activity = activity;
    }
}

include!("clipboard_popup.rs");

fn fixture() -> Viewer {
    Viewer {
        send_clipboard_images: true,
        send_clipboard: true,
        receive_clipboard: true,
        view_only: false,
        connection: Some(Mutex::default()),
        vnc_clipboard: None,
        clipboard_sync: None,
        clipboard_image_written: None,
    }
}

#[derive(Default)]
struct Paint {
    labels: Vec<String>,
    frame: Option<(egui::Rect, egui::Rect)>,
}

fn render(
    ctx: &egui::Context,
    viewer: &Viewer,
    since: Instant,
    time: f64,
    connected: bool,
) -> Paint {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 480.0));
    let icon = egui::Rect::from_min_size(egui::pos2(80.0, 30.0), egui::vec2(32.0, 30.0));
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            ..Default::default()
        },
        |ctx| viewer.show_clipboard_image_popup(ctx, icon, connected, Some(since)),
    );
    let style = egui::Frame::popup(&ctx.style()).rounding(10.0);
    fn read(shape: &egui::epaint::Shape, clip: egui::Rect, style: egui::Frame, paint: &mut Paint) {
        use egui::epaint::Shape;
        match shape {
            Shape::Text(text) if text.opacity_factor > 0.01 => {
                paint.labels.push(text.galley.job.text.clone());
            }
            Shape::Rect(frame)
                if frame.rounding == style.rounding
                    && frame.fill == style.fill
                    && frame.stroke == style.stroke =>
            {
                paint.frame = Some((frame.rect, clip));
            }
            Shape::Vec(children) => {
                for child in children {
                    read(child, clip, style, paint);
                }
            }
            _ => {}
        }
    }
    let mut paint = Paint::default();
    for shape in output.shapes {
        read(&shape.shape, shape.clip_rect, style, &mut paint);
    }
    if let Some((frame, clip)) = paint.frame {
        assert_eq!(frame.min, icon.left_bottom() + egui::vec2(0.0, 5.0));
        assert_eq!(clip, screen);
    }
    paint
}

impl Paint {
    fn has(&self, text: &str) -> bool {
        self.frame.is_some() && self.labels.iter().any(|label| label == text)
    }
}

#[test]
fn exact_renderer_shows_both_directions_under_the_icon() {
    let ctx = egui::Context::default();
    crate::lucide::setup_lucide_font(&ctx);
    let mut viewer = fixture();
    let since = Instant::now() - Duration::from_secs(1);
    viewer.set_activity(ImageActivity {
        sending: Some(Instant::now()),
        ..ImageActivity::default()
    });
    render(&ctx, &viewer, since, 0.0, true);
    assert!(render(&ctx, &viewer, since, 0.2, true).has("Sending clipboard image"));

    viewer.set_activity(ImageActivity {
        sent: Some(Instant::now()),
        ..ImageActivity::default()
    });
    let sent = render(&ctx, &viewer, since, 0.3, true);
    assert!(sent.has("Image sent to remote"));
    assert!(!sent
        .labels
        .iter()
        .any(|label| label.to_lowercase().contains("paste")));

    viewer.set_activity(ImageActivity {
        receiving: Some(Instant::now()),
        ..ImageActivity::default()
    });
    let receive = render(&ctx, &viewer, since, 0.4, true);
    assert!(receive.has("Receiving clipboard image"));
    assert!(!receive.labels.iter().any(|label| label.contains('%')));

    viewer.set_activity(ImageActivity::default());
    viewer.vnc_clipboard = Some((since, FixtureBridge(false, Some(0), None)));
    assert!(render(&ctx, &viewer, since, 0.45, true).has("Receiving clipboard image"));
    viewer.vnc_clipboard = Some((since, FixtureBridge(false, Some(4096), None)));
    let bridge = render(&ctx, &viewer, since, 0.5, true);
    assert!(bridge.has("Receiving clipboard image"));
    assert!(bridge.has("4.0 KB"));

    viewer.vnc_clipboard = Some((since, FixtureBridge(true, None, None)));
    assert!(render(&ctx, &viewer, since, 0.6, true).has("Sending clipboard image"));
    viewer.vnc_clipboard = Some((since, FixtureBridge(false, None, Some(Instant::now()))));
    assert!(render(&ctx, &viewer, since, 0.7, true).has("Image sent to remote"));
    viewer.view_only = true;
    assert!(render(&ctx, &viewer, since, 0.8, true).labels.is_empty());
    viewer.view_only = false;
    viewer.vnc_clipboard = None;
    viewer.clipboard_sync = Some(FixtureSync(Instant::now()));
    render(&ctx, &viewer, since, 0.9, true);
    let writing = render(&ctx, &viewer, since, 1.1, true);
    assert!(writing.has("Copying image to this PC"), "{:?}", writing.labels);
    assert!(!writing.has("Image copied to this PC"));
    viewer.clipboard_sync = None;
    viewer.clipboard_image_written = Some((since, Instant::now()));
    assert!(render(&ctx, &viewer, since, 1.2, true).has("Image copied to this PC"));
}

#[test]
fn exact_renderer_does_not_display_stale_or_disallowed_activity() {
    let ctx = egui::Context::default();
    crate::lucide::setup_lucide_font(&ctx);
    let mut viewer = fixture();
    let since = Instant::now() - Duration::from_secs(1);
    viewer.set_activity(ImageActivity {
        sending: Some(Instant::now()),
        ..ImageActivity::default()
    });
    viewer.view_only = true;
    assert!(render(&ctx, &viewer, since, 0.0, true).labels.is_empty());

    viewer.view_only = false;
    viewer.send_clipboard_images = false;
    assert!(render(&ctx, &viewer, since, 0.1, true).labels.is_empty());

    viewer.send_clipboard_images = true;
    assert!(render(&ctx, &viewer, since, 0.2, false).labels.is_empty());

    viewer.set_activity(ImageActivity::default());
    viewer.vnc_clipboard = Some((
        since - Duration::from_secs(1),
        FixtureBridge(true, Some(4096), None),
    ));
    viewer.clipboard_sync = Some(FixtureSync(since - Duration::from_secs(1)));
    viewer.clipboard_image_written = Some((since - Duration::from_secs(1), Instant::now()));
    assert!(render(&ctx, &viewer, since, 0.3, true).labels.is_empty());
}
