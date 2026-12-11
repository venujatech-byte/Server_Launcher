//! Draw job status, timing, output, and reconciliation details.

use super::*;
use crate::docker::ui_kit::detail_card;

impl JobsView {
    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        queue: &JobQueue,
        connected: Option<&Engine>,
        builds: &crate::docker::builds::Builds,
        machine: &str,
    ) -> Option<u64> {
        let mut rebuild = None;
        page::panel(ui, |ui| {
            let job = self.selected.and_then(|id| {
                queue.records().iter().find(|job| {
                    let snapshot = job.snapshot();
                    snapshot.id == id && snapshot.target.machine == machine
                })
            });
            let Some(job) = job else {
                self.selected = None;
                ui.label("Select a job to see its details.");
                return;
            };
            let snapshot = job.snapshot();
            let p = page::theme(ui);
            let (operation, subject) = snapshot.details.label.split_once(" · ").map_or(
                (snapshot.details.label.as_str(), None),
                |(operation, subject)| (operation, Some(subject)),
            );
            let (status, color) = state_badge(ui, snapshot.state);
            ui.horizontal_wrapped(|ui| {
                ui.heading(RichText::new(operation).strong());
                if let Some(subject) = subject {
                    chip(ui, subject, p.info);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    chip(ui, &job_badge_label(snapshot.state, status), color);
                });
            });

            let (_, live) = job.activity();
            let build = job.build_output();
            let stored = if snapshot.output.trim().is_empty() {
                live.as_ref()
            } else {
                snapshot.output.as_ref()
            };
            let report = match build.as_deref().filter(|output| !output.trim().is_empty()) {
                Some(output) if !stored.trim().is_empty() && output.trim() != stored.trim() => {
                    std::borrow::Cow::Owned(format!("{output}\n{stored}"))
                }
                Some(output) => std::borrow::Cow::Borrowed(output),
                None => std::borrow::Cow::Borrowed(stored),
            };
            ui.horizontal_wrapped(|ui| {
                if active(snapshot.state) {
                    let requested = job.cancel_requested();
                    let label = if requested {
                        "Cancel requested"
                    } else {
                        "Cancel job"
                    };
                    if ui
                        .add_enabled(!requested, egui::Button::new(label).fill(p.danger_subtle))
                        .clicked()
                    {
                        job.cancel();
                    }
                } else if snapshot.operation == "build" && snapshot.state != JobState::Unknown {
                    let available = connected.is_some_and(|engine| {
                        engine.job_target() == snapshot.target
                            && builds.can_rebuild(snapshot.id, &snapshot.target)
                    });
                    let label = format!("{}  Rebuild", crate::lucide::REFRESH_CW);
                    if ui
                        .add_enabled(available, page::focus_button(page::primary(ui, &label)))
                        .on_hover_text("Review the build settings before submitting a new build")
                        .on_disabled_hover_text(
                            "Connect to the original engine with the saved build settings.",
                        )
                        .clicked()
                    {
                        rebuild = Some(snapshot.id);
                    }
                }
                let has_output = !report.trim().is_empty();
                if ui
                    .add_enabled(
                        has_output,
                        page::focus_button(egui::Button::new(format!(
                            "{}  Copy output",
                            crate::lucide::COPY
                        ))),
                    )
                    .clicked()
                {
                    ui.ctx().copy_text(report.to_string());
                }
                if ui
                    .add_enabled(
                        has_output,
                        page::focus_button(egui::Button::new(format!(
                            "{}  Save log",
                            crate::lucide::DOWNLOAD
                        ))),
                    )
                    .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("docker-job.log")
                        .save_file()
                    {
                        use std::io::Write;
                        self.save_error = std::fs::File::create_new(path)
                            .and_then(|mut file| file.write_all(report.as_bytes()))
                            .err()
                            .map(|error| (snapshot.id, format!("Could not save log: {error}")));
                    }
                }
            });
            if let Some((_, error)) = self
                .save_error
                .as_ref()
                .filter(|(id, _)| *id == snapshot.id)
            {
                ui.colored_label(p.danger, error);
            }

            if active(snapshot.state) {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
                let (stage, _) = job.activity();
                let text = if snapshot.state == JobState::Queued {
                    "Waiting in the engine queue".to_owned()
                } else {
                    job.build_progress().unwrap_or_else(|| {
                        if stage.is_empty() {
                            "Starting".into()
                        } else {
                            stage.into()
                        }
                    })
                };
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text);
                });
            }

            egui::ScrollArea::vertical()
                .id_salt("docker-job-details")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    if snapshot.state == JobState::Failed {
                        egui::Frame::none()
                            .fill(p.bg_card.lerp_to_gamma(p.danger, 0.12))
                            .rounding(12.0)
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let label = if snapshot.started_at.is_some() {
                                    format!("{operation} failed after {}", elapsed(&snapshot))
                                } else {
                                    format!("{operation} failed")
                                };
                                ui.horizontal(|ui| {
                                    chip(ui, crate::lucide::X, p.danger);
                                    ui.vertical(|ui| {
                                        ui.colored_label(p.danger, RichText::new(label).strong());
                                        ui.label(if report.trim().is_empty() {
                                            "No error output was captured for this job."
                                        } else {
                                            "See the job output below."
                                        });
                                    });
                                });
                            });
                    }
                    if snapshot.state == JobState::Unknown {
                        self.unknown(ui, connected, &snapshot);
                    }
                    egui::Frame::none()
                        .fill(p.bg_subtle)
                        .rounding(10.0)
                        .inner_margin(egui::Margin::symmetric(9.0, 6.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let transport = if snapshot.target.machine == "This PC" {
                                "Local"
                            } else {
                                "SSH"
                            };
                            ui.allocate_ui_with_layout(
                                egui::vec2(
                                    ui.available_width(),
                                    ui.text_style_height(&egui::TextStyle::Small) + 4.0,
                                ),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    chip(ui, transport, p.text_muted);
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new("Target").small().color(p.text_muted),
                                            );
                                        },
                                    );
                                },
                            );
                            let endpoint = &snapshot.target.endpoint;
                            let machine_label = egui::Label::new(
                                RichText::new(&snapshot.target.machine).monospace().strong(),
                            )
                            .truncate();
                            let endpoint_label = egui::Label::new(
                                RichText::new(endpoint).monospace().color(p.text_muted),
                            )
                            .truncate();
                            if ui.available_width() >= 380.0 {
                                ui.columns(2, |columns| {
                                    columns[0]
                                        .add(machine_label)
                                        .on_hover_text(&snapshot.target.machine);
                                    columns[1]
                                        .add(endpoint_label.halign(egui::Align::Max))
                                        .on_hover_text(endpoint);
                                });
                            } else {
                                ui.add(machine_label)
                                    .on_hover_text(&snapshot.target.machine);
                                ui.add(endpoint_label).on_hover_text(endpoint);
                            }
                        });
                    let time_card = |label, at: Option<SystemTime>| {
                        let at = at.map(chrono::DateTime::<chrono::Local>::from);
                        (
                            label,
                            at.map_or_else(
                                || "—".into(),
                                |date| date.format("%H:%M:%S").to_string(),
                            ),
                            at.map_or_else(String::new, |date| date.format("%b %-d").to_string()),
                        )
                    };
                    let metrics = [
                        time_card("Queued", Some(snapshot.queued_at)),
                        time_card("Started", snapshot.started_at),
                        time_card("Finished", snapshot.finished_at),
                        (
                            "Elapsed",
                            elapsed(&snapshot),
                            if snapshot.finished_at.is_some() {
                                "total".into()
                            } else {
                                String::new()
                            },
                        ),
                    ];
                    let cols = if ui.available_width() >= 440.0 { 4 } else { 2 };
                    for row in metrics.chunks(cols) {
                        ui.columns(cols, |columns| {
                            for (column, (label, value, note)) in columns.iter_mut().zip(row) {
                                detail_card(column, |ui| {
                                    ui.colored_label(p.text_muted, *label);
                                    ui.add(
                                        egui::Label::new(RichText::new(value).strong()).truncate(),
                                    );
                                    ui.label(RichText::new(note).small().color(p.text_muted));
                                });
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.strong("Output");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::Frame::none()
                                .fill(p.bg_input)
                                .rounding(100.0)
                                .inner_margin(2.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        page::detail_tab(ui, &mut self.errors_only, true, "Errors");
                                        page::detail_tab(ui, &mut self.errors_only, false, "All");
                                    });
                                });
                            if snapshot.operation == "build" {
                                egui::Frame::none()
                                    .fill(p.bg_input)
                                    .rounding(100.0)
                                    .inner_margin(2.0)
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            page::detail_tab(ui, &mut self.raw_output, true, "Raw");
                                            page::detail_tab(
                                                ui,
                                                &mut self.raw_output,
                                                false,
                                                "Steps",
                                            );
                                        });
                                    });
                            }
                        });
                    });
                    self.output(ui, &report, snapshot.operation == "build");
                });
        });
        rebuild
    }

    fn output(&self, ui: &mut Ui, text: &str, build: bool) {
        let p = page::theme(ui);
        if build && !self.raw_output {
            let steps = build_steps(text);
            if !steps.is_empty() {
                egui::Frame::none()
                    .fill(p.terminal_bg)
                    .rounding(12.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let mut shown = false;
                        for (index, step) in steps.iter().enumerate() {
                            if self.errors_only && step.state != "Failed" {
                                continue;
                            }
                            shown = true;
                            let color = match step.state {
                                "Failed" => p.danger,
                                "Done" | "Cached" => p.success,
                                _ => p.info,
                            };
                            ui.push_id(index, |ui| {
                                egui::Frame::none()
                                    .fill(if step.state == "Failed" {
                                        p.bg_subtle.lerp_to_gamma(p.danger, 0.10)
                                    } else {
                                        p.terminal_bg
                                    })
                                    .rounding(8.0)
                                    .inner_margin(6.0)
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    chip(ui, step.state, color);
                                                    ui.with_layout(
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(step.name)
                                                                        .monospace(),
                                                                )
                                                                .truncate(),
                                                            )
                                                            .on_hover_text(step.name);
                                                        },
                                                    );
                                                },
                                            );
                                        });
                                        if let Some(error) = step.error {
                                            ui.colored_label(
                                                p.danger,
                                                RichText::new(error).monospace(),
                                            );
                                        }
                                    })
                            });
                        }
                        if !shown {
                            ui.colored_label(
                                p.text_muted,
                                "No failed build steps in the captured output.",
                            );
                        }
                    });
                return;
            }
        }
        let visible = if self.errors_only {
            std::borrow::Cow::Owned(
                text.lines()
                    .filter(|line| {
                        let line = line.trim_start().to_ascii_lowercase();
                        line.contains("error:")
                            || line.contains("failed")
                            || line.starts_with("error")
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        } else {
            std::borrow::Cow::Borrowed(text)
        };
        if visible.trim().is_empty() {
            ui.colored_label(
                p.text_muted,
                if self.errors_only {
                    "No error lines in the captured output."
                } else {
                    "No job output to show."
                },
            );
        } else {
            page::code(ui, &visible);
        }
    }

    fn unknown(&mut self, ui: &mut Ui, connected: Option<&Engine>, snapshot: &JobSnapshot) {
        let check = self.checks.entry(snapshot.id).or_default();
        ui.colored_label(
            page::theme(ui).warning,
            "The engine did not confirm this job’s outcome.",
        );
        if check.pending.is_some() {
            ui.label("Checking the current engine state…");
        }
        if let Some((at, result)) = &check.result {
            ui.label(
                RichText::new(format!("Checked {} · {result}", stamp(Some(*at))))
                    .color(page::theme(ui).text_muted),
            );
        }
        let engine = connected.filter(|engine| engine.job_target() == snapshot.target);
        if ui
            .add_enabled(
                engine.is_some() && check.pending.is_none(),
                egui::Button::new("Recheck engine state"),
            )
            .on_disabled_hover_text("Connect to this job’s engine to check its current state.")
            .clicked()
        {
            if let Some(engine) = engine {
                start_check(
                    ui,
                    engine,
                    snapshot.details.probe.clone(),
                    check,
                    self.epoch,
                );
            }
        }
    }
}

struct Step<'a> {
    name: &'a str,
    state: &'static str,
    error: Option<&'a str>,
}

fn build_steps(text: &str) -> Vec<Step<'_>> {
    let mut steps: Vec<Step<'_>> = Vec::new();
    let mut ids = HashMap::new();
    let mut last_failed = None;
    for line in text.lines() {
        if let Some((state, name)) = line.split_once(" · ") {
            let state = match state {
                "Running" => "Running",
                "Done" => "Done",
                "Cached" => "Cached",
                "Failed" => "Failed",
                _ => continue,
            };
            if let Some(step) = steps.iter_mut().find(|step| step.name == name) {
                step.state = state;
            } else {
                steps.push(Step {
                    name,
                    state,
                    error: None,
                });
            }
            last_failed = (state == "Failed").then(|| name);
            continue;
        }
        if let Some((id, rest)) = line.strip_prefix('#').and_then(|line| line.split_once(' ')) {
            if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            if let Some(&index) = ids.get(id) {
                let step: &mut Step<'_> = &mut steps[index];
                if rest == "CACHED" {
                    step.state = "Cached";
                } else if rest.starts_with("DONE") {
                    step.state = "Done";
                } else if rest.starts_with("ERROR:") {
                    step.state = "Failed";
                    step.error = Some(rest);
                }
            } else if rest.starts_with('[') {
                ids.insert(id, steps.len());
                steps.push(Step {
                    name: rest,
                    state: "Running",
                    error: None,
                });
            }
        } else if let Some(name) = last_failed.take() {
            if let Some(step) = steps.iter_mut().find(|step| step.name == name) {
                step.error = Some(line);
            }
        }
    }
    steps
}

#[cfg(test)]
#[test]
fn build_steps_resolve_plain_and_structured_output() {
    let steps = build_steps("#1 [internal] load Dockerfile\n#1 DONE 0.1s\nRunning · compile\nFailed · compile\nerror from compiler");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].state, "Done");
    assert_eq!(steps[1].state, "Failed");
    assert_eq!(steps[1].error, Some("error from compiler"));
}
