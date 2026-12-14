impl Viewer {
    fn show_password_retry(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, status: &str) {
        let mut retry = false;
        ui.with_layout(
            egui::Layout::centered_and_justified(egui::Direction::TopDown),
            |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.heading("Sign-in needs a password");
                    ui.label(status);
                    ui.add_space(8.0);
                    ui.label(
                        "Enter a password for this session. It will not be saved.",
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut *self.password_entry)
                            .password(true)
                            .hint_text("Password"),
                    );
                    if self.protocol == DesktopProtocol::Vnc {
                        ui.label("Classic VNC accepts at most 8 password bytes.");
                    }
                    let valid = !self.password_entry.is_empty()
                        && (self.protocol != DesktopProtocol::Vnc
                            || self.password_entry.len() <= 8);
                    retry = ui
                        .add_enabled(
                            valid,
                            egui::Button::new("Connect for this session"),
                        )
                        .clicked();
                });
            },
        );
        if retry {
            if let Some(host) = &self.session_host {
                self.session_password = Some(std::mem::take(&mut self.password_entry));
                self.connection = Some(start_connection(
                    host.clone(),
                    &self.config_path,
                    &self.rdp_options,
                    self.protocol,
                    if self.dynamic_resize {
                        self.last_window_size
                    } else {
                        None
                    },
                    self.session_password.clone(),
                    ctx,
                ));
                self.texture = None;
                ctx.request_repaint();
            }
        }
    }
}
