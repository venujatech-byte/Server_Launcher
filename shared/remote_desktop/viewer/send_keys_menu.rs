impl Viewer {
    fn show_send_keys_menu(&mut self, ui: &mut egui::Ui, connected: bool) {
        ui.add_enabled_ui(connected && !self.view_only, |ui| {
            ui.spacing_mut().interact_size = egui::vec2(30.0, 28.0);
            ui.spacing_mut().button_padding = egui::vec2(6.0, 5.0);
            let send_keys = ui.menu_button(toolbar_icon_text(crate::lucide::KEY), |ui| {
                for &(label, keys) in VIEWER_SHORTCUTS {
                    if ui.button(label).clicked() {
                        self.send_keys(keys);
                        ui.close_menu();
                    }
                }
                ui.menu_button("Function keys", |ui| {
                    for number in 1..=12 {
                        if ui.button(format!("F{number}")).clicked() {
                            self.send_keys(&[0xffbd + number]);
                            ui.close_menu();
                        }
                    }
                });
            });
            send_keys
                .response
                .hover_tip("Send a keyboard shortcut to the remote PC");
        });
    }
}
