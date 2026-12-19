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
        self.show_clipboard_image_popup(ctx, response.rect, connected, connected_since);
        if response.clicked() {
            self.send_clipboard_images = !self.send_clipboard_images;
            ctx.data_mut(|data| data.insert_persisted(egui::Id::new("clipboard_images"), self.send_clipboard_images));
            self.sync_outgoing_images();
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
                if let Some(paths) = crate::file_picker::FileDialog::new()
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
