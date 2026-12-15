//! Show grouped BuildKit steps and the progress summary for a job.

use super::{chip, page, JobState};
use super::super::build_steps::{instruction, Group, Step};
use crate::{docker::ui_kit::detail_card, lucide};
use egui::{RichText, Ui};

pub(super) fn summary(ui: &mut Ui, steps: &[Step], state: JobState) {
    let p = page::theme(ui);
    detail_card(ui, |ui| {
        let (label, color) = if state == JobState::Running {
            ("● Building", p.info)
        } else {
            (state.label("Unknown"), state.color(&p))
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

pub(super) fn details(ui: &mut Ui, job_id: u64, steps: &[Step], errors_only: bool) {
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
                    row(ui, job_id, step);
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

fn row(ui: &mut Ui, job_id: u64, step: &Step) {
    let id = ui.make_persistent_id(("docker-job-step", job_id, &step.plain_id, &step.name));
    let mut open = ui.data(|data| data.get_temp(id).unwrap_or(false));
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
            let header = ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    let arrow = if open { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT };
                    ui.colored_label(p.text_muted, arrow);
                    if step.state == "Running" {
                        ui.add(egui::Spinner::new().size(15.0).color(color));
                    } else {
                        chip(ui, icon, color);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        chip(ui, step.state, color);
                        if ui.available_width() >= 134.0 {
                            let time = step.time.clone().or_else(|| {
                                if step.state != "Running" {
                                    return None;
                                }
                                let started =
                                    chrono::DateTime::parse_from_rfc3339(step.started.as_deref()?).ok()?;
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
                                .on_hover_text(&step.name);
                        });
                    });
                },
            );
            let response = ui
                .interact(header.response.rect, id, egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                open = !open;
                ui.data_mut(|data| data.insert_temp(id, open));
            }
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::CollapsingHeader,
                    ui.is_enabled(),
                    open,
                    &step.name,
                )
            });
            if response.has_focus() {
                ui.painter()
                    .rect_stroke(response.rect.expand(1.0), 6.0, (1.5, p.text_primary));
            }
            if open {
                let line = |text: RichText| egui::Label::new(text.monospace()).wrap().selectable(true);
                ui.add(line(RichText::new(&step.name).strong()));
                if step.output.is_empty() {
                    ui.colored_label(p.text_muted, "No separate output captured. See Raw → All for the full log.");
                } else {
                    let tint = if step.state == "Failed" { p.danger } else { p.log_stdout };
                    ui.add(line(RichText::new(&step.output).color(tint)));
                }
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
