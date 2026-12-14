//! Collect project options and start project detection.

mod setup;

use super::*;

impl ProjectReview {
    pub(super) fn mode_tabs(&mut self, ui: &mut Ui) {
        if self.facts.is_some() && !self.profile.is_some_and(|p| matches!(p.setup, Setup::Stack | Setup::Service)) {
            let mut custom = self.profile.is_some_and(|p| p.setup == Setup::Custom);
            if ui.checkbox(&mut custom, "Use a custom runtime image").changed() {
                self.clear_preview();
                if custom {
                    self.profile = Some(Profile::custom());
                    self.production = false;
                    self.custom_base.clear();
                    self.startup.clear();
                } else if let Some(facts) = self.facts.take() {
                    self.apply_detection(facts);
                }
            }
        }
        if let Some(profile) = self.profile {
            ui.horizontal_wrapped(|ui| {
                ui.strong(profile.name);
                if matches!(profile.setup, Setup::Npm | Setup::Stack) {
                    field_label(ui, profile.base);
                }
            });
            return;
        }
        if self.facts.is_none() { return; }
        let was_production = self.production;
        ui.horizontal_wrapped(|ui| {
            card(page::theme(ui).bg_input)
                .inner_margin(3.0)
                .rounding(100.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        page::filter(ui, &mut self.production, true, "Production static");
                        page::filter(ui, &mut self.production, false, "Development");
                    });
                });
            let description = if self.production {
                "Builds your app and serves the finished files with Nginx."
            } else {
                "Runs the development server inside the container."
            };
            field_label(ui, description);
        });
        if was_production != self.production {
            self.clear_preview();
        }
    }

    pub(super) fn form(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        let p = page::theme(ui);
        section(ui, p.bg_card, |ui| self.project_folder(ui, hosts));
        let mut changed = section(ui, p.bg_card, |ui| self.detected_setup(ui));
        if !self.is_stack() {
            changed |= section(ui, p.bg_card, |ui| self.image_and_port(ui));
        }
        if changed {
            self.clear_preview();
        }
    }

    fn project_folder(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        field_label(ui, "Project folder");
        let width = ui.available_width();
        let wide = width >= 530.0;
        let folder_fields = |ui: &mut Ui| {
            let source_changed = machine_picker(ui, "Source", &mut self.source, hosts);
            let reserve = if wide { 196.0 } else { 0.0 };
            let path_width = ui.available_width() - reserve;
            let directory_changed = ui
                .add_sized(
                    [path_width, ui.spacing().interact_size.y],
                    crate::docker::ui_kit::text_input(
                        ui, egui::TextEdit::singleline(&mut self.directory).font(egui::TextStyle::Monospace),
                        "Absolute project path",
                    ).desired_width(f32::INFINITY),
                )
                .changed();
            if source_changed || directory_changed {
                self.launch = dockerize::Launch::default();
                self.exposed = false;
                self.source_binding = hosts
                    .iter()
                    .find(|host| host.id == self.source)
                    .map(crate::docker::ssh_engine::profile_binding);
                self.clear_detection();
            }
            if wide {
                self.detect_controls(ui, hosts);
            }
        };
        if width >= 300.0 {
            ui.horizontal_top(folder_fields);
        } else {
            ui.vertical(folder_fields);
        }
        if !wide {
            ui.horizontal_wrapped(|ui| self.detect_controls(ui, hosts));
        }
        ui.horizontal_wrapped(|ui| {
            field_label(ui, "Build on");
            if machine_picker(ui, "Build on", &mut self.target, hosts) {
                self.exposed = false;
                self.target_binding = hosts
                    .iter()
                    .find(|host| host.id == self.target)
                    .map(crate::docker::ssh_engine::profile_binding);
                self.clear_preview();
            }
            let engine = if self.target == "local" {
                "Local engine"
            } else {
                "SSH engine"
            };
            crate::docker::ui_kit::chip(ui, engine, page::theme(ui).text_muted);
        });
    }

    fn detect_controls(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost]) {
        if self.detecting.is_some() {
            ui.spinner();
            ui.label("Reading project metadata");
            return;
        }
        let detected = self.facts.is_some();
        if detected {
            let label = format!("{}  Detected", crate::lucide::CHECK);
            crate::docker::ui_kit::chip(ui, &label, page::theme(ui).success);
        }
        let label = if detected {
            "Detect again"
        } else {
            "Detect project"
        };
        if ui
            .add(page::focus_button(egui::Button::new(label)))
            .clicked()
        {
            self.clear_detection();
            self.error = self.detect(ui.ctx(), hosts).err();
        }
    }

    fn image_and_port(&mut self, ui: &mut Ui) -> bool {
        let p = page::theme(ui);
        ui.strong("Image and port");
        let mut changed = false;
        field_row(ui, 2, 310.0, |index, ui| {
            if index == 0 {
                field_label(ui, "Image tag");
                changed |= text_field(ui, &mut self.image, "my-app:dev");
            } else {
                field_label(ui, "Published port");
                changed |= port_field(ui, &mut self.published_port);
            }
        });
        let mut options = Vec::new();
        if self.production {
            options.push((
                &mut self.spa,
                "SPA fallback",
                "Serve index.html for unknown routes.",
            ));
        }
        options.push((
            &mut self.exposed,
            "Expose on network",
            "Off keeps the host binding on 127.0.0.1.",
        ));
        options.push((
            &mut self.compose,
            "Include compose.yaml",
            "Adds a ready-to-run Compose file.",
        ));
        let count = options.len();
        field_row(ui, count, count as f32 * 165.0, |index, ui| {
            let (value, title, detail) = &mut options[index];
            card(p.bg_subtle)
                .inner_margin(egui::Margin::symmetric(7.0, 2.0))
                .show(ui, |ui| {
                    changed |= crate::remote_desktop::ui_kit::switch(ui, value, title, None, &p)
                        .on_hover_text(*detail)
                        .changed();
                });
        });
        if self.exposed {
            ui.colored_label(
                p.warning,
                "Public · Docker port publishing can bypass host firewall rules.",
            );
        }
        changed
    }

    pub(super) fn detect(&mut self, ctx: &Context, hosts: &[SshRemoteHost]) -> Result<(), String> {
        if services::packaged(self.launch) {
            self.apply_detection(dockerize::detect(|_| Ok(false), |_, _| Ok(None))?);
            return Ok(());
        }
        let directory = self.directory.clone();
        let host = if self.source == "local" {
            if !Path::new(&directory).is_absolute() {
                return Err("Enter an absolute project folder on This PC.".into());
            }
            None
        } else {
            Some(
                hosts
                    .iter()
                    .find(|host| host.id == self.source)
                    .cloned()
                    .ok_or("Choose an available source machine.")?,
            )
        };
        self.detecting = Some(start_review(ctx, move |cancel| match host {
            Some(host) => dockerize::detect_remote(&host, &directory, cancel),
            None => dockerize::detect_local(Path::new(&directory)).map(|facts| (directory, facts)),
        })?);
        Ok(())
    }
}

pub(super) fn field_label(ui: &mut Ui, title: &str) {
    ui.colored_label(page::theme(ui).text_muted, title);
}

fn text_field(ui: &mut Ui, value: &mut String, hint: &str) -> bool {
    ui.add_sized(
        [ui.available_width(), ui.spacing().interact_size.y],
        crate::docker::ui_kit::text_input(ui, egui::TextEdit::singleline(value), hint).desired_width(f32::INFINITY),
    )
    .changed()
}

fn port_field(ui: &mut Ui, port: &mut u16) -> bool {
    ui.add_sized(
        [ui.available_width(), ui.spacing().interact_size.y],
        egui::DragValue::new(port).range(1..=u16::MAX),
    )
    .changed()
}

fn field_row(ui: &mut Ui, count: usize, min_width: f32, mut field: impl FnMut(usize, &mut Ui)) {
    if ui.available_width() >= min_width {
        ui.columns(count, |columns| {
            for (index, column) in columns.iter_mut().enumerate() {
                field(index, column);
            }
        });
    } else {
        for index in 0..count {
            field(index, ui);
        }
    }
}

pub(super) fn section<R>(ui: &mut Ui, fill: Color32, content: impl FnOnce(&mut Ui) -> R) -> R {
    card(fill)
        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
}
