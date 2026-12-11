//! Render raw output or BuildKit progress with grouped steps.

use super::{chip, page, state_badge, JobSnapshot, JobState, JobsView};
use crate::{docker::ui_kit::detail_card, lucide};
use egui::{Color32, RichText, Ui};
use std::collections::HashMap;

impl JobsView {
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

        if build && !self.raw_output {
            let mut steps = build_steps(text);
            if !steps.is_empty() {
                if job.state != JobState::Running {
                    for step in &mut steps {
                        if matches!(step.state, "Pending" | "Running") {
                            step.state = "Incomplete";
                        }
                    }
                }
                summary(ui, &steps, job.state);
                details(ui, &steps, self.errors_only);
                return;
            }
        }
        raw(ui, text, self.errors_only);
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

fn summary(ui: &mut Ui, steps: &[Step<'_>], state: JobState) {
    let p = page::theme(ui);
    detail_card(ui, |ui| {
        let (label, color) = if state == JobState::Running {
            ("● Building", p.info)
        } else {
            state_badge(ui, state)
        };
        let groups = [
            ("Done", "done", p.success),
            ("Cached", "cached", p.success.gamma_multiply(0.58)),
            ("Running", "running", p.accent),
            ("Pending", "pending", p.text_muted),
            ("Failed", "failed", p.danger),
            ("Incomplete", "incomplete", p.warning),
        ]
        .map(|(state, label, color)| {
            (
                steps.iter().filter(|step| step.state == state).count(),
                label,
                color,
            )
        });
        ui.horizontal_wrapped(|ui| {
            chip(ui, label, color);
            if let Some(number) = steps
                .iter()
                .find(|step| step.state == "Running" && step.number().is_some())
                .and_then(Step::number)
            {
                ui.colored_label(p.text_muted, format!("Step {number} is running"));
            }
            let counts = groups
                .iter()
                .filter(|(count, _, _)| *count > 0)
                .map(|(count, label, _)| format!("{count} {label}"))
                .collect::<Vec<_>>()
                .join(", ");
            ui.colored_label(p.text_muted, format!("{} steps · {counts}", steps.len()));
        });
        let (track, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), egui::Sense::hover());
        ui.painter().rect_filled(track, 3.0, p.bg_button);
        let mut left = track.left();
        for (count, _, tint) in groups {
            if count > 0 {
                let right =
                    (left + track.width() * count as f32 / steps.len() as f32).min(track.right());
                let segment = egui::Rect::from_min_max(
                    egui::pos2(left, track.top()),
                    egui::pos2(right, track.bottom()),
                );
                ui.painter().rect_filled(segment, 2.0, tint);
                left = right;
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Setup,
    Dockerfile,
    Other,
}

fn details(ui: &mut Ui, steps: &[Step<'_>], errors_only: bool) {
    let p = page::theme(ui);
    egui::Frame::none()
        .fill(p.terminal_bg)
        .rounding(12.0)
        .inner_margin(7.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut shown = false;
            for (group, label) in [
                (Group::Setup, "Setup"),
                (Group::Dockerfile, "Dockerfile stages"),
                (Group::Other, "Other build steps"),
            ] {
                let visible = steps.iter().filter(|step| {
                    step.group() == group && (!errors_only || step.state == "Failed")
                });
                let count = visible.clone().count();
                if count == 0 {
                    continue;
                }
                if shown {
                    ui.add_space(3.0);
                }
                shown = true;
                ui.horizontal(|ui| {
                    ui.add_space(5.0);
                    ui.label(RichText::new(label).small().strong().color(p.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let done = visible
                            .clone()
                            .filter(|step| matches!(step.state, "Done" | "Cached"))
                            .count();
                        let caption = if errors_only {
                            format!("{count} failed")
                        } else if done == count {
                            format!("{done} done or cached")
                        } else {
                            format!("{done}/{count} done or cached")
                        };
                        ui.label(RichText::new(caption).small().color(p.text_muted));
                    });
                });
                for step in visible {
                    row(ui, step);
                }
            }
            if !shown {
                ui.colored_label(
                    p.text_muted,
                    "No failed build steps in the captured output.",
                );
            }
        });
}

fn row(ui: &mut Ui, step: &Step<'_>) {
    let p = page::theme(ui);
    let (icon, color, fill) = match step.state {
        "Done" => (lucide::CHECK, p.success, p.terminal_bg),
        "Cached" => (lucide::ZAP, p.success.gamma_multiply(0.78), p.terminal_bg),
        "Failed" => (
            lucide::X,
            p.danger,
            p.terminal_bg.lerp_to_gamma(p.danger, 0.11),
        ),
        "Running" => ("", p.info, p.terminal_bg.lerp_to_gamma(p.accent, 0.14)),
        _ => ("○", p.text_muted, p.terminal_bg),
    };
    let row = egui::Frame::none()
        .fill(fill)
        .rounding(8.0)
        .inner_margin(6.0)
        .show(ui, |ui| {
            let height = ui.spacing().interact_size.y;
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    if step.state == "Running" {
                        ui.add(egui::Spinner::new().size(15.0).color(color));
                    } else {
                        chip(ui, icon, color);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        chip(ui, step.state, color);
                        if ui.available_width() >= 134.0 {
                            let time = step.time.map(str::to_owned).or_else(|| {
                                if step.state != "Running" {
                                    return None;
                                }
                                let started =
                                    chrono::DateTime::parse_from_rfc3339(step.started?).ok()?;
                                let elapsed = chrono::Utc::now()
                                    .signed_duration_since(started)
                                    .num_seconds()
                                    .max(0);
                                Some(format!("{elapsed}s"))
                            });
                            ui.add_sized(
                                [36.0, height],
                                egui::Label::new(
                                    RichText::new(time.unwrap_or_default())
                                        .small()
                                        .monospace()
                                        .color(p.text_muted),
                                )
                                .truncate(),
                            );
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            if let Some(number) =
                                step.number().filter(|_| ui.available_width() >= 78.0)
                            {
                                ui.label(
                                    RichText::new(number)
                                        .small()
                                        .monospace()
                                        .color(p.text_muted),
                                );
                            }
                            let name = step.caption();
                            let mut text = egui::text::LayoutJob::default();
                            let mut font = egui::TextStyle::Monospace.resolve(ui.style());
                            font.size = font.size.min(11.5);
                            let format = |color| egui::TextFormat {
                                font_id: font.clone(),
                                color,
                                ..Default::default()
                            };
                            if let Some((keyword, remainder)) = instruction(name) {
                                text.append(keyword, 0.0, format(p.info));
                                text.append(remainder, 0.0, format(p.text_secondary));
                            } else {
                                text.append(name, 0.0, format(p.text_secondary));
                            }
                            ui.add(egui::Label::new(text).truncate())
                                .on_hover_text(step.name);
                        });
                    });
                },
            );
            if let Some(error) = step.error {
                ui.colored_label(p.danger, RichText::new(error).monospace());
            }
        })
        .response
        .rect;
    if step.state == "Running" {
        let marker = egui::Rect::from_center_size(
            row.left_center() + egui::vec2(1.5, 0.0),
            egui::vec2(3.0, row.height() - 14.0),
        );
        ui.painter().rect_filled(marker, 2.0, p.accent);
    }
}

fn raw(ui: &mut Ui, text: &str, errors_only: bool) {
    let p = page::theme(ui);
    let visible = if errors_only {
        std::borrow::Cow::Owned(
            text.lines()
                .filter(|line| {
                    let line = line.trim_start().to_ascii_lowercase();
                    line.contains("error:") || line.contains("failed") || line.starts_with("error")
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
            if errors_only {
                "No error lines in the captured output."
            } else {
                "No job output to show."
            },
        );
    } else {
        page::code(ui, &visible);
    }
}

struct Step<'a> {
    name: &'a str,
    state: &'static str,
    error: Option<&'a str>,
    time: Option<&'a str>,
    started: Option<&'a str>,
}

impl<'a> Step<'a> {
    fn prefix(&self) -> Option<(&'a str, &'a str)> {
        self.name.strip_prefix('[')?.split_once("] ")
    }

    fn caption(&self) -> &'a str {
        self.prefix().map_or(self.name, |(prefix, body)| {
            if matches!(prefix, "internal" | "auth") || self.number().is_some() {
                body
            } else {
                self.name
            }
        })
    }

    fn number(&self) -> Option<&'a str> {
        let (prefix, _) = self.prefix()?;
        let number = prefix.split_whitespace().last()?;
        let (step, count) = number.split_once('/')?;
        (step.parse::<u32>().is_ok() && count.parse::<u32>().is_ok()).then_some(number)
    }

    fn group(&self) -> Group {
        if self
            .prefix()
            .is_some_and(|(prefix, _)| matches!(prefix, "internal" | "auth"))
        {
            Group::Setup
        } else if self.number().is_some() || instruction(self.name).is_some() {
            Group::Dockerfile
        } else {
            Group::Other
        }
    }
}

fn instruction(text: &str) -> Option<(&str, &str)> {
    let index = text.find(' ')?;
    let (keyword, remainder) = text.split_at(index);
    matches!(
        keyword,
        "FROM"
            | "RUN"
            | "COPY"
            | "ADD"
            | "WORKDIR"
            | "ENV"
            | "ARG"
            | "LABEL"
            | "USER"
            | "EXPOSE"
            | "CMD"
            | "ENTRYPOINT"
            | "VOLUME"
            | "HEALTHCHECK"
            | "STOPSIGNAL"
            | "SHELL"
            | "ONBUILD"
    )
    .then_some((keyword, remainder))
}

fn build_steps(text: &str) -> Vec<Step<'_>> {
    let mut steps: Vec<Step<'_>> = Vec::new();
    let mut ids = HashMap::new();
    let mut last_failed = None;
    for line in text.lines() {
        if let Some((state, name)) = line.split_once(" · ").filter(|(state, _)| {
            matches!(*state, "Pending" | "Running" | "Done" | "Cached" | "Failed")
        }) {
            let state = match state {
                "Pending" => "Pending",
                "Running" => "Running",
                "Done" => "Done",
                "Cached" => "Cached",
                "Failed" => "Failed",
                _ => unreachable!(),
            };
            let (name, timing) = name
                .rsplit_once('\t')
                .filter(|(_, value)| value.starts_with("Elapsed ") || value.starts_with("Started "))
                .unwrap_or((name, ""));
            let time = timing.strip_prefix("Elapsed ");
            let started = timing.strip_prefix("Started ");
            let index = if let Some(index) = steps.iter().position(|step| step.name == name) {
                steps[index].state = state;
                steps[index].time = time.or(steps[index].time);
                steps[index].started = started.or(steps[index].started);
                index
            } else {
                let index = steps.len();
                steps.push(Step {
                    name,
                    state,
                    error: None,
                    time,
                    started,
                });
                index
            };
            last_failed = (state == "Failed").then_some(index);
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
                } else if rest == "DONE" || rest.starts_with("DONE ") {
                    step.state = "Done";
                    step.time = rest.strip_prefix("DONE ").filter(|time| !time.is_empty());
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
                    time: None,
                    started: None,
                });
            }
        } else if let Some(index) = last_failed.take() {
            steps[index].error = Some(line);
        }
    }
    steps
}

#[cfg(test)]
#[test]
fn build_steps_group_plain_and_structured_output_with_elapsed_times() {
    let steps = build_steps("#1 [internal] load Dockerfile\n#1 DONE 0.1s\nRunning · [builder 1/2] RUN npm ci\tElapsed 2.0s\nFailed · [builder 1/2] RUN npm ci\nerror from compiler");
    assert_eq!(steps.len(), 2);
    assert!(steps[0].group() == Group::Setup);
    assert_eq!(steps[0].time, Some("0.1s"));
    assert!(steps[1].group() == Group::Dockerfile);
    assert_eq!(steps[1].number(), Some("1/2"));
    assert_eq!(steps[1].caption(), "RUN npm ci");
    assert_eq!(steps[1].state, "Failed");
    assert_eq!(steps[1].time, Some("2.0s"));
    assert_eq!(steps[1].error, Some("error from compiler"));
}
