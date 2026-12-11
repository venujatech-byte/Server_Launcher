//! Configure a shell or run a single command on the selected container.

use super::exec_backend::{exec_command, open, run};
use crate::docker::{page, ui_kit::requests::Read, valid_container_id, Engine};
use egui::{RichText, Ui};

#[derive(Default)]
pub(super) struct Exec {
    shell: Option<&'static str>,
    user: String,
    directory: String,
    command: String,
    shell_error: Option<String>,
    result: Option<Result<String, String>>,
    pending: Option<Read<String>>,
}

impl Exec {
    pub(super) fn close(&mut self) {
        *self = Self::default();
    }

    pub(super) fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        engine_name: &str,
        selected: Option<&serde_json::Value>,
        stale: bool,
    ) {
        let Some(info) = selected else {
            ui.label("Select a running container to open its shell.");
            return;
        };
        if let Some(result) = Read::poll(&mut self.pending) {
            self.result = Some(result);
        }
        let id = info["Id"].as_str().unwrap_or_default();
        let blocked = if stale {
            Some("Refresh the engine connection before running a command.")
        } else if info["State"]["Status"].as_str() != Some("running") || !valid_container_id(id) {
            Some("Exec is available for running containers.")
        } else {
            None
        };
        let p = page::theme(ui);
        egui::ScrollArea::vertical()
            .id_salt("docker-exec")
            .show(ui, |ui| {
                card(ui, |ui| {
                    ui.colored_label(p.text_muted, "Runs on");
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(engine_name);
                        ui.label(
                            RichText::new(engine.target().context())
                                .monospace()
                                .color(p.text_muted),
                        );
                    });
                });
                card(ui, |ui| self.shell_panel(ui, engine, id, blocked));
                card(ui, |ui| self.command_panel(ui, engine, id, blocked));
            });
    }

    fn shell_panel(&mut self, ui: &mut Ui, engine: &Engine, id: &str, blocked: Option<&str>) {
        let p = page::theme(ui);
        ui.strong("Interactive shell");
        let field = |ui: &mut Ui, index: usize, state: &mut Self| {
            ui.colored_label(p.text_muted, ["Shell", "User", "Working directory"][index]);
            if index == 0 {
                egui::ComboBox::from_id_salt("docker-exec-shell")
                    .width((ui.available_width() - 12.0).max(60.0))
                    .selected_text(state.shell.unwrap_or("/bin/sh"))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut state.shell, Some("/bin/sh"), "/bin/sh");
                        ui.selectable_value(&mut state.shell, Some("/bin/bash"), "/bin/bash");
                    });
            } else {
                let field = if index == 1 {
                    &mut state.user
                } else {
                    &mut state.directory
                };
                ui.add(
                    crate::docker::ui_kit::text_input(
                        ui,
                        egui::TextEdit::singleline(field),
                        "Container default",
                    )
                    .desired_width(f32::INFINITY),
                );
            }
        };
        if ui.available_width() >= 390.0 {
            ui.columns(3, |columns| {
                for (index, column) in columns.iter_mut().enumerate() {
                    field(column, index, self);
                }
            });
        } else {
            for index in 0..3 {
                field(ui, index, self);
            }
        }
        let shell = self.shell.unwrap_or("/bin/sh");
        let command = exec_command(
            engine.target(),
            id,
            self.user.trim(),
            self.directory.trim(),
            shell,
            None,
        );
        ui.colored_label(p.text_muted, "Command that will run");
        match &command {
            Ok(command) => {
                let line = command.shell_command(true);
                egui::Frame::none()
                    .fill(p.terminal_bg)
                    .rounding(8.0)
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let width = (ui.available_width() - 36.0).max(10.0);
                            page::table_label(
                                ui,
                                width,
                                egui::Label::new(RichText::new(&line).monospace()),
                            )
                            .on_hover_text(&line);
                            if ui
                                .button(crate::lucide::COPY)
                                .on_hover_text("Copy shell command")
                                .clicked()
                            {
                                ui.ctx().copy_text(line.clone());
                            }
                        });
                    });
            }
            Err(error) => {
                ui.colored_label(p.warning, error);
            }
        }
        ui.horizontal_wrapped(|ui| {
            let help = match engine {
                Engine::Local(_) => "Opens in a local terminal.",
                Engine::Remote(_) => "Opens a terminal and connects over SSH.",
            };
            ui.colored_label(p.text_muted, help);
            let label = format!("{}  Open shell in terminal", crate::lucide::TERMINAL);
            if ui
                .add_enabled(
                    blocked.is_none() && command.is_ok(),
                    page::focus_button(page::primary(ui, &label)),
                )
                .on_disabled_hover_text(blocked.unwrap_or("Check the shell options."))
                .clicked()
            {
                self.shell_error = command.and_then(|command| open(engine, command)).err();
            }
        });
        if let Some(error) = &self.shell_error {
            ui.colored_label(p.danger, error);
        }
    }

    fn command_panel(&mut self, ui: &mut Ui, engine: &Engine, id: &str, blocked: Option<&str>) {
        let p = page::theme(ui);
        ui.strong("Run one command");
        let mut run_clicked = false;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 70.0).max(24.0);
            ui.add_sized(
                [width, ui.spacing().interact_size.y],
                crate::docker::ui_kit::text_input(
                    ui,
                    egui::TextEdit::singleline(&mut self.command).font(egui::TextStyle::Monospace),
                    "e.g. ls -la /app/data/storage",
                )
                .desired_width(f32::INFINITY),
            );
            let run_label = format!("{}  Run", crate::lucide::PLAY);
            run_clicked = ui
                .add_enabled(
                    blocked.is_none() && self.pending.is_none() && !self.command.trim().is_empty(),
                    page::focus_button(page::primary(ui, &run_label)),
                )
                .on_disabled_hover_text(
                    blocked.unwrap_or("Enter a command or wait for the current command."),
                )
                .clicked();
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(p.text_muted, "Quick");
            for command in ["ls -la", "env", "ps aux", "df -h", "cat /etc/os-release"] {
                if ui
                    .button(RichText::new(command).monospace())
                    .on_hover_text("Fill the command field")
                    .clicked()
                {
                    self.command = command.into();
                }
            }
        });
        if run_clicked {
            let shell = self.shell.unwrap_or("/bin/sh");
            match exec_command(
                engine.target(),
                id,
                self.user.trim(),
                self.directory.trim(),
                shell,
                Some(&self.command),
            ) {
                Ok(command) => {
                    self.result = None;
                    self.pending = Some(Read::start(ui, engine, move |engine, cancel| {
                        run(engine, command, cancel)
                    }));
                }
                Err(error) => self.result = Some(Err(error)),
            }
        }
        if let Some(reason) = blocked {
            ui.colored_label(p.warning, reason);
        }
        if self.pending.is_some() {
            ui.spinner();
        }
        match &self.result {
            Some(Ok(output)) => page::code(ui, output),
            Some(Err(error)) => {
                ui.colored_label(p.danger, error);
            }
            None => page::code(
                ui,
                "Commands run once, without a terminal. Output appears here.",
            ),
        }
    }
}

fn card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(page::theme(ui).bg_subtle)
        .rounding(12.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}
