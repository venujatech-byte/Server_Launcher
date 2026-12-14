impl Viewer {
    fn show_resolution_menu(&mut self, ui: &mut egui::Ui, connected: bool, reload: &mut bool) {
        if self.protocol == DesktopProtocol::Rdp {
            if self.connection.is_some() {
                let mut resize_to_fit = self.dynamic_resize;
                let mut requested_size = None;
                ui
                    .add_enabled_ui(
                        connected && !self.view_only,
                        |ui| {
                            ui.menu_button(
                                toolbar_icon_text(crate::lucide::MONITOR),
                                |ui| {
                                    ui.checkbox(&mut resize_to_fit, "Resize to fit window");
                                    toolbar_divider(ui);
                                    for size in [
                                        [426, 240],
                                        [640, 360],
                                        [854, 480],
                                        [960, 540],
                                        [1280, 720],
                                        [1024, 768],
                                        [1366, 768],
                                        [1600, 900],
                                        [1920, 1080],
                                    ] {
                                        if ui
                                            .button(format!("{} × {}", size[0], size[1]))
                                            .clicked()
                                        {
                                            requested_size = Some(size);
                                            ui.close_menu();
                                        }
                                    }
                                },
                            )
                            .response
                        }
                    )
                    .inner
                    .hover_tip("Change remote display resolution");
                if resize_to_fit != self.dynamic_resize {
                    self.dynamic_resize = resize_to_fit;
                    self.last_window_size = None;
                }
                if let Some(size) = requested_size {
                    self.dynamic_resize = false;
                    *reload = true;
                    self.last_window_size = Some(size);
                }
            }
        }
        if self.protocol == DesktopProtocol::Vnc {
            if let Some(connection) = &self.connection {
                let connection = connection.lock().unwrap();
                let menu = ui
                    .add_enabled_ui(
                        connected && !self.view_only && connection.vnc_screen.is_some(),
                        |ui| {
                            ui.scope(|ui| {
                                ui.spacing_mut().interact_size = egui::vec2(30.0, 28.0);
                                ui.spacing_mut().button_padding = egui::vec2(6.0, 5.0);
                                ui.menu_button(toolbar_icon_text(crate::lucide::MONITOR), |ui| {
                                for size in [
                                    [426, 240],
                                    [640, 360],
                                    [854, 480],
                                    [960, 540],
                                    [1280, 720],
                                    [1024, 768],
                                    [1366, 768],
                                    [1600, 900],
                                    [1920, 1080],
                                    [2560, 1440],
                                ] {
                                    if ui
                                        .button(format!("{} × {}", size[0], size[1]))
                                        .clicked()
                                    {
                                        if let Some(screen) = connection.vnc_screen {
                                            connection.send_input(Input::VncResize {
                                                size,
                                                screen,
                                            });
                                        }
                                        ui.close_menu();
                                    }
                                }
                            })
                            .response
                            }).inner
                        },
                    )
                    .inner
                    .hover_tip("Change remote display resolution");
                if connection.vnc_screen.is_none() {
                    menu.disabled_hover_tip(
                        "The VNC server must support single-screen remote resizing.",
                    );
                }
            }
        }
    }
}
