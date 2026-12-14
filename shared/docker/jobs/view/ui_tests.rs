//! Exercise the real job-details controls without creating an engine or worker.

use super::super::{Job, JobDetails};
use super::*;
use crate::docker::builds::{Builds, Progress};
use egui::{epaint::Shape, Context, Event, Pos2, Rect};
use std::sync::{Arc, Mutex};

const LOG: &str = "Done · [internal] load build definition\nError: fixture output";

fn job(id: u64, progress: &str) -> Job {
    let mut job = Job::from_snapshot(
        JobSnapshot {
            target: JobTarget {
                machine: "This PC".into(),
                endpoint: "default".into(),
            },
            operation: "build".into(),
            id,
            details: JobDetails {
                label: "Build image · example:latest".into(),
                probe: Probe::Engine,
            },
            state: JobState::Running,
            queued_at: SystemTime::UNIX_EPOCH,
            started_at: Some(SystemTime::now()),
            finished_at: None,
            output: LOG.into(),
        },
        Arc::default(),
        None,
    );
    let mut live = Progress::default();
    live.summary = Some(progress.into());
    job.build = Some(Arc::new(Mutex::new(live)));
    job
}

struct Fixture {
    ctx: Context,
    view: JobsView,
    builds: Builds,
    width: f32,
}

impl Fixture {
    fn new(width: f32) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        crate::lucide::setup_lucide_font(&ctx);
        super::super::super::ui_kit::set_theme(&ctx, &crate::theme::ThemeMode::default().palette());
        Self {
            ctx,
            view: JobsView::default(),
            builds: Builds::default(),
            width,
        }
    }

    fn render(&mut self, job: &Job, events: Vec<Event>) -> egui::FullOutput {
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(self.width, 650.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    page::match_widgets(ui);
                    page::panel(ui, |ui| {
                        self.view.render_job(ui, job, None, &self.builds);
                    });
                });
            },
        )
    }

    fn click(&mut self, job: &Job, label: &str) -> egui::FullOutput {
        let frame = self.render(job, vec![]);
        let pos = visible_text(&frame, label)
            .unwrap_or_else(|| panic!("missing {label}"))
            .center();
        self.render(job, vec![Event::PointerMoved(pos)]);
        let button = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        self.render(job, vec![button(true)]);
        self.render(job, vec![button(false)])
    }
}

fn visible_text(frame: &egui::FullOutput, suffix: &str) -> Option<Rect> {
    fn visit(shape: &Shape, clip: Rect, suffix: &str) -> Option<Rect> {
        match shape {
            Shape::Text(text) if text.galley.job.text.ends_with(suffix) && !text.galley.elided => {
                let rect = Rect::from_min_size(text.pos, text.galley.size());
                clip.expand(1.0).contains_rect(rect).then_some(rect)
            }
            Shape::Vec(shapes) => shapes.iter().find_map(|shape| visit(shape, clip, suffix)),
            _ => None,
        }
    }
    frame
        .shapes
        .iter()
        .find_map(|item| visit(&item.shape, item.clip_rect, suffix))
}

#[test]
fn running_job_keeps_full_progress_in_overview_and_log_tools_in_logs() {
    for width in [320.0, 650.0] {
        let mut ui = Fixture::new(width);
        let progress = "6 of 8 reported build steps completed";
        let job = job(1, progress);
        let overview = ui.render(&job, vec![]);
        let running = visible_text(&overview, "Running").unwrap();
        let cancel = visible_text(&overview, "Cancel job").unwrap();
        let tabs = visible_text(&overview, "Overview").unwrap();
        assert!(
            cancel.left() > running.right(),
            "{width}pt: running {running:?} cancel {cancel:?}"
        );
        assert!((running.center().y - cancel.center().y).abs() < 4.0);
        assert!(tabs.top() > cancel.bottom());
        assert!(visible_text(&overview, progress).unwrap().top() > tabs.bottom());
        assert!(visible_text(&overview, "Target").is_some());
        for label in ["Output", "Steps", "Raw", "Copy", "Save log"] {
            assert!(visible_text(&overview, label).is_none());
        }

        let logs = ui.click(&job, "Logs");
        assert!(visible_text(&logs, progress).is_none());
        assert!(visible_text(&logs, "Target").is_none());
        for label in ["Output", "Steps", "Raw", "Copy", "Save log"] {
            assert!(
                visible_text(&logs, label).is_some(),
                "missing {label} at {width}pt"
            );
        }
        let steps = visible_text(&logs, "Steps").unwrap();
        let raw = visible_text(&logs, "Raw").unwrap();
        let pill = logs
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Rect(frame)
                    if frame.rounding == egui::Rounding::same(100.0)
                        && frame.rect.contains_rect(steps.union(raw)) =>
                {
                    Some(frame.rect)
                }
                _ => None,
            })
            .expect("segmented Steps/Raw pill");
        assert!(
            pill.width() < 135.0,
            "segmented control took {}pt",
            pill.width()
        );
    }
}

#[test]
fn log_navigation_preserves_copy_and_cancel_and_resets_on_another_job() {
    let mut ui = Fixture::new(650.0);
    let first = job(1, "6 of 8 reported build steps completed");
    ui.render(&first, vec![]);
    let key = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let focused = (0..20).any(|_| {
        ui.render(&first, vec![key(egui::Key::Tab, true)]);
        let frame = ui.render(&first, vec![key(egui::Key::Tab, false)]);
        let Some(update) = frame.platform_output.accesskit_update else {
            return false;
        };
        update
            .nodes
            .iter()
            .any(|(id, node)| *id == update.focus && node.name() == Some("Logs"))
    });
    assert!(
        focused,
        "Logs must be reachable with Tab and reported as focused"
    );
    let logs = ui.render(&first, vec![key(egui::Key::Enter, true)]);
    assert!(visible_text(&logs, "Output").is_some(), "Enter opens Logs");
    ui.render(&first, vec![key(egui::Key::Enter, false)]);

    ui.click(&first, "Raw");
    ui.click(&first, "Errors");
    assert_eq!(ui.click(&first, "Copy").platform_output.copied_text, LOG);
    assert!(ui.view.raw_output && ui.view.errors_only);
    ui.click(&first, "Cancel job");
    assert!(first.cancel_requested());
    assert!(visible_text(&ui.render(&first, vec![]), "Cancel requested").is_some());

    let next = job(2, "2 of 3 reported build steps completed");
    let overview = ui.render(&next, vec![]);
    assert!(visible_text(&overview, "2 of 3 reported build steps completed").is_some());
    assert!(visible_text(&overview, "Save log").is_none());
    assert!(ui.view.raw_output && ui.view.errors_only);
}
