impl LauncherApp {
    fn show_server_editor_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        let modal_action = render_add_edit_modal(ctx, &mut self.add_edit_modal, p);
        match modal_action {
            ModalAction::SaveServer(new_cfg, old_key) => {
                self.add_edit_modal.open = false;
                if let Some(old_k) = old_key {
                    if let Some(s) = self.find_service_mut(&old_k) {
                        s.config = new_cfg;
                    }
                } else {
                    self.services.push(Service::new(new_cfg));
                }
                self.persist_config();
            }
            ModalAction::DeleteServer(k) => {
                self.add_edit_modal.open = false;
                if let Some(idx) = self.services.iter().position(|s| s.config.key == k) {
                    let mut s = self.services.remove(idx);
                    s.stop();
                    self.persist_config();
                    if self.active_tab == k {
                        self.active_tab = "overview".to_string();
                    }
                }
            }
            _ => {}
        }
    }
}
