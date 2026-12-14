impl LauncherApp {
    fn show_command_palette_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        let palette_items = self.collect_palette_actions();
        let palette_action = render_command_palette(ctx, &mut self.palette_modal, &palette_items, p);
        match palette_action {
            ModalAction::ExecutePaletteAction(PaletteAction::OpenRemoteDesktop(id, protocol)) => {
                if let Some(host) = self.ssh_hosts.iter().find(|host| host.id == id).cloned() {
                    self.open_remote_desktop(ctx, &host, protocol);
                }
            }
            ModalAction::ExecutePaletteAction(PaletteAction::StartServer(k)) => {
                if let Some(s) = self.find_service_mut(&k) {
                    s.start();
                }
            }
            ModalAction::ExecutePaletteAction(PaletteAction::StopServer(k)) => {
                if let Some(s) = self.find_service_mut(&k) {
                    s.stop();
                }
            }
            ModalAction::ExecutePaletteAction(PaletteAction::RestartServer(k)) => {
                if let Some(s) = self.find_service_mut(&k) {
                    s.restart();
                }
            }
            ModalAction::ExecutePaletteAction(PaletteAction::SelectTab(k)) => {
                self.active_tab = k;
            }
            ModalAction::ExecutePaletteAction(PaletteAction::RunAction { key, command }) => {
                self.run_service_action(&key, &command);
            }
            ModalAction::ExecutePaletteAction(PaletteAction::OpenLink(url)) => {
                ctx.open_url(egui::OpenUrl::new_tab(&url));
            }
            ModalAction::ExecutePaletteAction(PaletteAction::StartGroup(g)) => {
                self.start_group(&g);
            }
            ModalAction::ExecutePaletteAction(PaletteAction::StopGroup(g)) => {
                self.stop_group(&g);
            }
            ModalAction::ExecutePaletteAction(PaletteAction::StartAll) => {
                self.start_all();
            }
            ModalAction::ExecutePaletteAction(PaletteAction::StopAll) => {
                self.stop_all();
            }
            ModalAction::ExecutePaletteAction(PaletteAction::SetTheme(thm_id)) => {
                let thm = ThemeMode::from_id_str(&thm_id);
                self.theme = thm;
                let pal = thm.palette();
                ctx.set_visuals(pal.egui_visuals());
                self.last_applied_palette = Some(pal);
                self.persist_config();
            }
            ModalAction::ExecutePaletteAction(PaletteAction::ToggleAppAutostart) => {
                if !self.legacy_settings_action_allowed() {
                    return;
                }
                let current = crate::autostart::is_app_autostart_enabled();
                let _ = crate::autostart::set_app_autostart(!current);
                self.app_autostart = !current;
                self.persist_config();
            }
            ModalAction::ExecutePaletteAction(PaletteAction::ToggleServerAutostart(k)) => {
                if let Some(s) = self.find_service_mut(&k) {
                    s.config.autostart = !s.config.autostart;
                    self.persist_config();
                }
            }
            _ => {}
        }
    }
}
