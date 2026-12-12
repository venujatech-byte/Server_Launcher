//! Render raw output or BuildKit progress with grouped steps.

use super::{page, tab_steps::{details, summary}, JobSnapshot, JobState, JobsView};
use crate::lucide;
use egui::{Color32, RichText, Ui};
use std::sync::Arc;
use super::super::build_steps::{build_steps, Step};

pub(super) struct OutputReport {
    build: Option<Arc<str>>,
    stored: Arc<str>,
    text: Arc<str>,
    errors: Option<String>,
    steps: Option<(bool, Vec<Step>)>,
}

impl OutputReport {
    fn errors(&mut self) -> &str {
        self.errors.get_or_insert_with(|| {
            self.text.lines().filter(|line| {
                let line = line.trim_start().to_ascii_lowercase();
                line.contains("error:") || line.contains("failed") || line.starts_with("error")
            }).collect::<Vec<_>>().join("\n")
        })
    }

    fn steps(&mut self, running: bool) -> &[Step] {
        if self.steps.as_ref().is_some_and(|(was_running, _)| *was_running != running) {
            self.steps = None;
        }
        &self.steps.get_or_insert_with(|| {
            let mut steps = build_steps(&self.text);
            if !running {
                for step in &mut steps {
                    if matches!(step.state, "Pending" | "Running") {
                        step.state = "Incomplete";
                    }
                }
            }
            (running, steps)
        }).1
    }
}

impl JobsView {
    pub(super) fn output_report(&mut self, build: Option<Arc<str>>, stored: Arc<str>) -> Arc<str> {
        if let Some(report) = &self.output_report {
            let same_build = match (&report.build, &build) {
                (Some(previous), Some(current)) => Arc::ptr_eq(previous, current),
                (None, None) => true,
                _ => false,
            };
            if same_build && Arc::ptr_eq(&report.stored, &stored) {
                return Arc::clone(&report.text);
            }
        }
        let text = match build.as_ref().filter(|text| !text.trim().is_empty()) {
            Some(text) if !stored.trim().is_empty() && text.trim() != stored.trim() => {
                Arc::from(format!("{text}\n{stored}"))
            }
            Some(text) => Arc::clone(text),
            None => Arc::clone(&stored),
        };
        self.output_report = Some(OutputReport { build, stored, text: Arc::clone(&text), steps: None, errors: None });
        text
    }

    pub(super) fn output(&mut self, ui: &mut Ui, text: &str, job: &JobSnapshot) {
        let build = job.operation == "build";
        let p = page::theme(ui);
        let mut controls = |ui: &mut Ui| {
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                |ui| {
                    let copy = egui::Button::new(format!("{}  Copy", lucide::COPY))
                        .fill(p.bg_button)
                        .stroke(egui::Stroke::NONE)
                        .rounding(100.0);
                    if ui
                        .add_enabled(!text.trim().is_empty(), page::focus_button(copy))
                        .on_hover_text("Copy full job output")
                        .clicked()
                    {
                        ui.ctx().copy_text(text.to_owned());
                    }
                    segments(ui, &mut self.errors_only, "All", "Errors", p.danger);
                    if build {
                        segments(ui, &mut self.raw_output, "Steps", "Raw", p.text_muted);
                    }
                },
            );
        };
        if ui.available_width() >= 380.0 {
            ui.horizontal(|ui| {
                ui.strong("Output");
                controls(ui);
            });
        } else {
            ui.strong("Output");
            controls(ui);
        }
        ui.add_space(3.0);

        if let Some(report) = &mut self.output_report {
            if build && !self.raw_output {
                let steps = report.steps(job.state == JobState::Running);
                if !steps.is_empty() {
                    summary(ui, steps, job.state);
                    details(ui, steps, self.errors_only);
                    return;
                }
            }
            raw(ui, if self.errors_only { report.errors() } else { text }, self.errors_only);
        }
    }
}

fn segments(ui: &mut Ui, selected: &mut bool, first: &str, second: &str, second_color: Color32) {
    let p = page::theme(ui);
    egui::Frame::none()
        .fill(p.bg_input)
        .rounding(100.0)
        .inner_margin(2.0)
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (value, label, color) in
                    [(false, first, p.text_muted), (true, second, second_color)]
                {
                    let active = *selected == value;
                    let button = egui::Button::new(RichText::new(label).color(if active {
                        p.text_primary
                    } else {
                        color
                    }))
                    .fill(if active {
                        p.bg_button
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(egui::Stroke::NONE)
                    .rounding(100.0)
                    .selected(active);
                    if ui.add(page::focus_button(button)).clicked() {
                        *selected = value;
                    }
                }
            });
        });
}

fn raw(ui: &mut Ui, visible: &str, errors_only: bool) {
    let p = page::theme(ui);
    if visible.trim().is_empty() {
        ui.colored_label(
            p.text_muted,
            if errors_only {
                "No error lines in the captured output."
            } else {
                "No job output to show."
            },
        );
    } else {
        page::code(ui, visible);
    }
}

#[cfg(test)]
#[test]
fn output_report_reuses_unchanged_snapshots_and_invalidates_on_change() {
    let mut view = JobsView::default();
    let build: Arc<str> = "build progress".into();
    let stored: Arc<str> = "engine output".into();
    let first = view.output_report(Some(Arc::clone(&build)), Arc::clone(&stored));
    assert_eq!(first.as_ref(), "build progress\nengine output");
    let unchanged = view.output_report(Some(Arc::clone(&build)), stored);
    assert!(Arc::ptr_eq(&first, &unchanged));
    let duplicate = view.output_report(Some(Arc::clone(&build)), Arc::clone(&build));
    assert!(Arc::ptr_eq(&build, &duplicate));
}

#[cfg(test)]
#[test]
fn build_step_cache_keeps_live_steps_and_reclassifies_finished_jobs() {
    let mut view = JobsView::default();
    let stored: Arc<str> = "Running · [internal] load config".into();
    let _ = view.output_report(None, Arc::clone(&stored));
    let steps = view.output_report.as_mut().unwrap().steps(true);
    assert_eq!(steps[0].state, "Running");
    let first = steps.as_ptr();
    assert_eq!(view.output_report.as_mut().unwrap().steps(true).as_ptr(), first);
    assert_eq!(view.output_report.as_mut().unwrap().steps(false)[0].state, "Incomplete");
    let _ = view.output_report(None, "Done · [internal] load config".into());
    assert_eq!(view.output_report.as_mut().unwrap().steps(false)[0].state, "Done");
}

#[test]
fn filtered_errors_follow_the_output_snapshot() {
    let mut view = JobsView::default();
    let _ = view.output_report(None, "info\n Error: a\nFAILED b".into());
    let report = view.output_report.as_mut().unwrap();
    let first = report.errors();
    assert_eq!(first, " Error: a\nFAILED b");
    let ptr = first.as_ptr();
    assert_eq!(report.errors().as_ptr(), ptr);
    let _ = view.output_report(None, "done".into());
    assert!(view.output_report.as_mut().unwrap().errors().is_empty());
}
