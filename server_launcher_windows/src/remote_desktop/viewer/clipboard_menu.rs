impl Viewer {
    fn clipboard_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        connected: bool,
        connected_since: Option<Instant>,
        x11_display: Option<u16>,
    ) {
        let rdp = self.protocol == DesktopProtocol::Rdp;
        let send = self.send_clipboard && !self.view_only;
        let enabled = connected && (send || self.receive_clipboard) && (rdp || x11_display.is_some());
        let response = toolbar_toggle_button(
            ui,
            crate::lucide::CLIPBOARD,
            match (rdp, self.send_clipboard_images) {
                (true, true) => "Stop syncing copied images. Right-click to share files.",
                (true, false) => "Sync copied images. Right-click to share files.",
                (false, _) if x11_display.is_none() => "Set a custom X11 clipboard display in the VNC profile for this port.",
                (false, true) => "Stop syncing clipboard images over SSH.",
                (false, false) => "Sync clipboard images over SSH. Requires xclip on the VNC host.",
            },
            self.send_clipboard_images,
            enabled,
        );
        let (sending_image, ssh_image_bytes) = self.vnc_clipboard.as_ref()
            .map_or((false, 0), |(_, bridge)| bridge.image_progress());
        let image_notice = self.clipboard_notice.as_ref().and_then(|(time, text)| {
            if time.elapsed() >= Duration::from_secs(3) { return None; }
            match text.as_str() {
                "Remote clipboard image copied to this device." => Some("Image copied to this PC"),
                "Image available on the remote clipboard." => Some("Image copied to remote"),
                _ => None,
            }
        });
        if connected && (sending_image || image_notice.is_some() || ssh_image_bytes > 0 || self.connection.as_ref().is_some_and(|connection| {
            connection.lock().unwrap().receiving_clipboard_image
        })) {
            egui::Area::new(egui::Id::new("clipboard_image_progress"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .fixed_pos(response.rect.left_bottom() + egui::vec2(0.0, 5.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style())
                        .rounding(10.0)
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                transfer_icon(ui, crate::lucide::CLIPBOARD, true, 22.0);
                                if sending_image {
                                    ui.spinner();
                                    ui.label("Sending clipboard image");
                                } else if let Some(notice) = image_notice.filter(|_| ssh_image_bytes == 0) {
                                    ui.label(notice);
                                } else {
                                    ui.spinner();
                                    ui.label("Receiving clipboard image");
                                }
                                if ssh_image_bytes > 0 {
                                    ui.label(crate::sensors::format_bytes(ssh_image_bytes));
                                }
                            });
                        });
                });
        }
        if response.clicked() {
            self.send_clipboard_images = !self.send_clipboard_images;
            ctx.data_mut(|data| data.insert_persisted(egui::Id::new("clipboard_images"), self.send_clipboard_images));
            if let Some(clipboard) = &self.clipboard_sync {
                clipboard.set_send_images(self.send_clipboard_images && send);
            }
            self.sync_incoming_images();
            ctx.request_repaint();
        }
        if enabled && send {
            let mut choose_files = false;
            response.context_menu(|ui| {
                if rdp && self.session_host.as_ref().is_some_and(|host| {
                    host.rdp.as_ref().is_some_and(|profile| {
                        profile.gateway.trim().is_empty() && (profile.same_username_as_ssh
                            || profile.username.trim() == host.user.trim())
                    })
                }) {
                    ui.label("X11 clipboard display");
                    ui.label("Run echo $DISPLAY inside this RDP desktop.");
                    ui.text_edit_singleline(&mut self.rdp_clipboard_display_entry);
                    let display = parse_clipboard_display(&self.rdp_clipboard_display_entry);
                    if ui.add_enabled(display.is_some(), egui::Button::new("Use X11 for this session")).clicked() {
                        self.rdp_clipboard_display = display;
                        self.vnc_clipboard = None;
                        self.send_clipboard_images = true;
                        if let Some(clipboard) = &self.clipboard_sync {
                            clipboard.set_send_images(true);
                            clipboard.resend_local_image();
                        }
                        ui.close_menu();
                        ctx.request_repaint();
                    }
                    ui.separator();
                }
                if self.send_clipboard_images && ui.button("Resend copied image").clicked() {
                    if let Some(clipboard) = &self.clipboard_sync {
                        clipboard.resend_local_image();
                    }
                    ui.close_menu();
                }
                if rdp && ui.button("Share files with the remote PC…").clicked() {
                    choose_files = true;
                    ui.close_menu();
                }
            });
            if choose_files {
                if let Some(paths) = rfd::FileDialog::new()
                    .set_title("Share files with the remote PC")
                    .pick_files()
                {
                    if let Some(connection) = &self.connection {
                        let connection = connection.lock().unwrap();
                        if connection.connected && connection.connected_since == connected_since {
                            connection.send_input(Input::ClipboardFiles(paths));
                            self.clipboard_notice = Some((Instant::now(), "Files offered to the remote clipboard".into()));
                        }
                    }
                }
            }
        }
    }
}
