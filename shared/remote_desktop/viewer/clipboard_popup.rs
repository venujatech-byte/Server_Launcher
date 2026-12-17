mod clipboard_popup_state {
    include!("clipboard_popup_state.rs");
}

impl Viewer {
    fn show_clipboard_image_popup(
        &self,
        ctx: &egui::Context,
        icon_rect: egui::Rect,
        connected: bool,
        connected_since: Option<Instant>,
    ) {
        use self::clipboard_popup_state::{Popup, Signals};

        let Some(since) = connected_since.filter(|_| connected && self.send_clipboard_images)
        else {
            return;
        };
        let (ssh_sending, ssh_received_bytes, ssh_sent) = self
            .vnc_clipboard
            .as_ref()
            .filter(|(started, _)| *started == since)
            .map_or((false, None, None), |(_, bridge)| bridge.image_progress());
        let rdp = self
            .connection
            .as_ref()
            .map(|connection| connection.lock().unwrap().clipboard_image_activity)
            .unwrap_or_default();
        let signals = Signals {
            rdp_receiving: rdp.receiving,
            rdp_sending: rdp.sending,
            rdp_sent: rdp.sent,
            ssh_sending,
            ssh_received_bytes,
            ssh_sent,
            writing_image: self.clipboard_sync.as_ref().and_then(|sync| sync.image_pending_since()),
            copied_to_local_clipboard: self
                .clipboard_image_written
                .filter(|(offered, _)| *offered >= since)
                .map(|(_, written)| written),
        };
        let Some((popup, remaining)) = signals.visible(
            Instant::now(),
            since,
            self.send_clipboard && !self.view_only,
            self.receive_clipboard,
        ) else {
            return;
        };
        if let Some(remaining) = remaining {
            ctx.request_repaint_after(remaining);
        }
        egui::Area::new(egui::Id::new("clipboard_image_progress"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .fixed_pos(icon_rect.left_bottom() + egui::vec2(0.0, 5.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .rounding(10.0)
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            transfer_icon(ui, crate::lucide::CLIPBOARD, true, 22.0);
                            match popup {
                                Popup::Sending => {
                                    ui.spinner();
                                    ui.label("Sending clipboard image");
                                }
                                Popup::Receiving { bytes } => {
                                    ui.spinner();
                                    ui.label("Receiving clipboard image");
                                    if bytes > 0 {
                                        ui.label(crate::sensors::format_bytes(bytes));
                                    }
                                }
                                Popup::Writing => {
                                    ui.spinner();
                                    ui.label("Copying image to this PC");
                                }
                                Popup::Complete(label) => {
                                    ui.label(label);
                                }
                            }
                        });
                    });
            });
    }
}
