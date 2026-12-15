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

    fn enter(&mut self, job: &Job, label: &str) -> egui::FullOutput {
        let key = |key, pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let focused = (0..20).any(|_| {
            self.render(job, vec![key(egui::Key::Tab, true)]);
            let frame = self.render(job, vec![key(egui::Key::Tab, false)]);
            let Some(update) = frame.platform_output.accesskit_update else {
                return false;
            };
            update
                .nodes
                .iter()
                .any(|(id, node)| *id == update.focus && node.name() == Some(label))
        });
        assert!(
            focused,
            "{label} must be reachable with Tab and reported as focused"
        );
        let pressed = self.render(job, vec![key(egui::Key::Enter, true)]);
        self.render(job, vec![key(egui::Key::Enter, false)]);
        pressed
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
    for width in [260.0, 320.0, 405.0, 650.0] {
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
        assert!(visible_text(&logs, "Output").is_none());
        let steps = visible_text(&logs, "Steps").unwrap();
        let mut right = steps.right();
        for label in ["Raw", "All", "Errors", "Copy", "Save log"] {
            let rect = visible_text(&logs, label)
                .unwrap_or_else(|| panic!("missing {label} at {width}pt"));
            assert!(
                rect.left() >= right + 6.0 && (rect.center().y - steps.center().y).abs() < 2.0,
                "{width}pt: Steps {steps:?}, {label} {rect:?} after {right}"
            );
            right = rect.right();
        }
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
    let logs = ui.enter(&first, "Logs");
    assert!(visible_text(&logs, "Steps").is_some(), "Enter opens Logs");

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

#[test]
fn wheel_moves_only_job_log_contents() {
    let job = job(1, "Working");
    let log: String = (0..80)
        .map(|n| format!("Done · [internal] fixture step {n}\n"))
        .collect();
    job.build.as_ref().unwrap().lock().unwrap().job_output = Some(log.into());
    for raw in [false, true] {
        let mut ui = Fixture::new(650.0);
        ui.view.raw_output = raw;
        ui.click(&job, "Logs");
        let before = ui.render(&job, vec![]);
        let content = |frame: &egui::FullOutput| {
            frame
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    Shape::Text(text) if text.galley.job.text.contains("fixture step 3") => {
                        Some((text.pos.y, item.clip_rect))
                    }
                    _ => None,
                })
                .expect("visible log contents")
        };
        let (start, clip) = content(&before);
        ui.render(
            &job,
            vec![
                Event::PointerMoved(clip.center()),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -100.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let after = ui.render(&job, vec![]);
        let (end, after_clip) = content(&after);
        assert!(end < start - 1.0, "raw={raw}: log did not scroll");
        assert_eq!(clip.top(), after_clip.top());
        let fixed = [
            "Build image",
            "Running",
            "Cancel job",
            "Overview",
            "Logs",
            "Steps",
            "Raw",
            "All",
            "Errors",
            "Copy",
            "Save log",
        ];
        for label in fixed.into_iter().chain((!raw).then_some("Building")) {
            let pinned = visible_text(&before, label).unwrap();
            assert!(pinned.bottom() < clip.top(), "{label} inside log area");
            assert_eq!(visible_text(&after, label), Some(pinned), "{label} moved");
        }
    }
}

#[test]
fn step_details_start_closed_and_keep_live_output_bound_to_its_row() {
    let job = job(1, "Working");
    let title =
        "[internal] load metadata for docker.io/library/node:24-bookworm-slim@sha256:1234567890";
    let line = "0.123 downloading layer with a very long response that must wrap instead of being truncated";
    let log =
        format!("#8 {title}\n#9 [internal] fetch context\n#8 {line}\n#9 ERROR: missing context");
    let set_log =
        |text: String| job.build.as_ref().unwrap().lock().unwrap().job_output = Some(text.into());
    set_log(log.clone());
    let mut ui = Fixture::new(320.0);
    let collapsed = ui.click(&job, "Logs");
    for text in [title, line, "ERROR: missing context"] {
        assert!(
            visible_text(&collapsed, text).is_none(),
            "{text} initially visible"
        );
    }
    let open = ui.enter(&job, title);
    assert!(visible_text(&open, title).is_some());
    assert!(visible_text(&open, line).is_some());
    assert!(visible_text(&open, "ERROR: missing context").is_none());
    set_log(format!("{log}\n#8 0.456 ready\n#8 DONE 0.5s"));
    let updated = ui.render(&job, vec![]);
    assert!(visible_text(&updated, "0.456 ready").is_some());
    let both = ui.click(&job, "fetch context");
    assert!(visible_text(&both, "0.456 ready").is_some());
    assert!(visible_text(&both, "ERROR: missing context").is_some());
    let second = ui.click(&job, crate::lucide::CHEVRON_DOWN);
    assert!(visible_text(&second, "0.456 ready").is_none());
    assert!(visible_text(&second, "ERROR: missing context").is_some());
    assert!(ui
        .click(&job, "Copy")
        .platform_output
        .copied_text
        .contains(line));
}

#[test]
fn structured_output_without_step_ids_remains_available_in_raw() {
    let job = job(1, "Working");
    job.build.as_ref().unwrap().lock().unwrap().job_output =
        Some("Running · [internal] inspect\nstream without a step ID".into());
    let mut ui = Fixture::new(650.0);
    ui.click(&job, "Logs");
    let open = ui.click(&job, "inspect");
    assert!(visible_text(&open, "[internal] inspect").is_some());
    assert!(visible_text(&open, "stream without a step ID").is_none());
    let raw = ui.click(&job, "Raw");
    assert!(visible_text(&raw, "Error: fixture output").is_some());
    assert!(ui
        .click(&job, "Copy")
        .platform_output
        .copied_text
        .contains("stream without a step ID"));
}
