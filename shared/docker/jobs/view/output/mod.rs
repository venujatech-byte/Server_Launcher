//! Render raw output or BuildKit progress with grouped steps.

mod tab_raw;
use tab_raw::raw;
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
        let text = super::super::output::combined_output(build.as_ref(), &stored);
        self.output_report = Some(OutputReport { build, stored, text: Arc::clone(&text), steps: None, errors: None });
        text
    }

    pub(super) fn output(
        &mut self,
        ui: &mut Ui,
        text: &str,
        job: &JobSnapshot,
        scroll: egui::ScrollArea,
    ) {
        let build = job.operation == "build";
        let p = page::theme(ui);
        let has_output = !text.trim().is_empty();
        ui.horizontal(|ui| {
            let compact = ui.available_width() < 280.0;
            if ui.available_width() < 365.0 {
                ui.spacing_mut().button_padding.x = if compact { 2.0 } else { 4.0 };
                ui.spacing_mut().item_spacing.x = 3.0;
            }
            let action = |icon: &str, label: &str| {
                if compact {
                    label.to_owned()
                } else {
                    format!("{icon}  {label}")
                }
            };
            if build {
                segments(ui, &mut self.raw_output, "Steps", "Raw", p.text_muted);
            }
            segments(ui, &mut self.errors_only, "All", "Errors", p.danger);
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if page::action_clicked(
                        ui,
                        has_output,
                        page::focus_button(egui::Button::new(action(lucide::DOWNLOAD, "Save log"))),
                        "No job output is available to save.",
                    ) {
                        if let Some(path) = crate::file_picker::FileDialog::new()
                            .set_file_name("docker-job.log")
                            .save_file()
                        {
                            use std::io::Write;
                            self.save_error = std::fs::File::create_new(path)
                                .and_then(|mut file| file.write_all(text.as_bytes()))
                                .err()
                                .map(|error| (job.id, format!("Could not save log: {error}")));
                        }
                    }
                    let copy = egui::Button::new(action(lucide::COPY, "Copy"))
                        .fill(p.bg_button)
                        .stroke(egui::Stroke::NONE)
                        .rounding(100.0);
                    if ui
                        .add_enabled(has_output, page::focus_button(copy))
                        .on_hover_text("Copy full job output")
                        .on_disabled_hover_text("No output is available to copy.")
                        .clicked()
                    {
                        ui.ctx().copy_text(text.to_owned());
                    }
                },
            );
        });
        if let Some((_, error)) = self.save_error.as_ref().filter(|(id, _)| *id == job.id) {
            ui.colored_label(p.danger, error);
        }
        ui.add_space(3.0);

        if let Some(report) = &mut self.output_report {
            if build && !self.raw_output {
                let steps = report.steps(job.state == JobState::Running);
                if !steps.is_empty() {
                    summary(ui, steps, job.state);
                    scroll.show(ui, |ui| details(ui, job.id, steps, self.errors_only));
                    return;
                }
            }
            let visible = if self.errors_only { report.errors() } else { text };
            scroll.show(ui, |ui| raw(ui, visible, self.errors_only));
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
            ui.horizontal(|ui| {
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
