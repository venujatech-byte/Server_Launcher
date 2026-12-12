//! Configure a stopped container in a bounded dialog with a scrollable form.

mod bindings;
mod fields;

use super::create_backend::Create;
use crate::docker::{
    jobs::{Job, JobQueue, JobState},
    page,
    ui_kit::{form_dialog, form_header, form_width, requests::Read},
    Engine,
};
use egui::{RichText, Ui};

impl Create {
    pub fn render(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) -> Option<Job> {
        if !self.open {
            return None;
        }
        if let Some(result) = Read::poll(&mut self.image_request) {
            self.images = Some(result);
        }
        const WIDTH: f32 = 500.0;
        let width = form_width(ui.ctx(), WIDTH);
        let height = (ui.ctx().screen_rect().height() - 48.0).clamp(120.0, 640.0);
        let mut close = false;
        let mut submitted = None;
        form_dialog(ui.ctx(), "docker-create", "New container", WIDTH)
            .fixed_size([width, height])
            .show(ui.ctx(), |ui| {
                close = form_header(ui, "New container", engine_name, true);
                let p = page::theme(ui);
                ui.label(
                    RichText::new("Creates a stopped container from an image on this engine.")
                        .small()
                        .color(p.text_muted),
                );
                let buttons_height = ui.spacing().interact_size.y;
                let gap = ui.spacing().item_spacing.y;
                let status_height = if self.error.is_some() || stale {
                    ui.text_style_height(&egui::TextStyle::Small) + gap
                } else {
                    0.0
                };
                let body_height =
                    (ui.available_height() - buttons_height - status_height - 2.0 * gap).max(12.0);
                let scroll = egui::ScrollArea::vertical()
                    .id_salt("create-container-form")
                    .max_height(body_height)
                    .min_scrolled_height(body_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.identity(ui, engine, stale);
                        self.published_ports(ui);
                        self.bind_mounts(ui);
                        self.environment_editor(ui);
                        self.resources(ui);
                    });
                let status = self
                    .error
                    .as_deref()
                    .map(|error| (error, p.danger))
                    .or(stale.then_some((
                        "Wait for the engine connection before creating a container.",
                        p.warning,
                    )));
                if let Some((message, color)) = status {
                    ui.add(
                        egui::Label::new(RichText::new(message).small().color(color)).truncate(),
                    )
                    .on_hover_text(message);
                }
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui
                            .add_enabled(
                                !stale,
                                page::focus_button(page::primary(ui, "Create container")),
                            )
                            .on_disabled_hover_text("Wait for the engine connection.")
                            .clicked()
                        {
                            let windows_local = cfg!(windows) && matches!(engine, Engine::Local(_));
                            match self.flags(windows_local).and_then(|(args, environment)| {
                                queue
                                    .submit_create(engine, args, environment)
                                    .map_err(|error| error.to_string())
                            }) {
                                Ok(job) => {
                                    submitted = Some(job);
                                    close = true;
                                }
                                Err(error) => self.error = Some(error),
                            }
                        }
                        close |= ui
                            .add(page::focus_button(egui::Button::new("Cancel")))
                            .clicked();
                        if ui.available_width() > 185.0 {
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "Start it from Containers after creation.",
                                            )
                                            .small()
                                            .color(p.text_muted),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                        }
                    },
                );
                if close {
                    egui::scroll_area::State::default().store(ui.ctx(), scroll.id);
                }
            });
        if close {
            *self = Self::default();
        }
        submitted
    }
}

pub fn job_message(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "Container creation queued.",
        JobState::Running => "Creating container…",
        JobState::Succeeded => "Container created.",
        JobState::Failed => {
            "Container creation failed. Check the image and settings on this engine."
        }
        JobState::Canceled => "Container creation canceled.",
        JobState::Unknown => "Creation outcome unknown. Check the container list before retrying.",
    }
}
