impl LauncherApp {
    fn show_workspace(&mut self, ctx: &Context, p: &crate::theme::ThemePalette, listener_dialog_open: bool) {
        if self.sidebar_tab_machine != self.selected_machine {
            let previous = std::mem::replace(&mut self.sidebar_tab_machine, self.selected_machine.clone());
            if previous == "local" || self.ssh_hosts.iter().any(|host| host.id == previous) {
                self.machine_sidebar_tabs.insert(previous, self.active_sidebar_tab);
            }
            self.active_sidebar_tab = self.machine_sidebar_tabs.get(&self.selected_machine)
                .copied().unwrap_or(SidebarTab::Servers);
        }

        if self.active_sidebar_tab != SidebarTab::Docker {
            self.docker_page.stop_events();
        }
        if self.active_sidebar_tab == SidebarTab::Docker {
            crate::docker::page::set_theme(ctx, p);
            egui::CentralPanel::default()
                .frame(Frame::none().fill(p.bg_main).inner_margin(12.0))
                .show(ctx, |ui| {
                    if listener_dialog_open { ui.disable(); }
                    if self.docker_page.render(ui, &self.selected_machine, &self.ssh_hosts) {
                        let host = self.ssh_hosts.iter().find(|host| host.id == self.selected_machine);
                        self.queue_systemd_action(PendingSudoAction::ServiceAction {
                            unit: "docker.service".into(),
                            action: "restart",
                            user_mode: false,
                        }, host, None);
                        ctx.request_repaint();
                    }
                });
            if let Some(id) = self.docker_page.take_ssh_refresh() {
                if let Some(host) = self.ssh_hosts.iter().find(|host| host.id == id) {
                    self.ensure_remote_connected(host, true);
                }
            }
            if self.docker_page.take_sudo_hosts_changed() {
                self.persist_config();
            }
        } else if self.selected_machine == "local" {
            self.show_local_workspace(ctx, p);
        } else if let Some(adb_dev) = self.adb_devices.iter().find(|d| d.id == self.selected_machine).cloned() {
            // ═════════════════════════════════════════════════════════════════
            // ADB ANDROID DEVICE COCKPIT
            // ═════════════════════════════════════════════════════════════════
            self.render_adb_tauri_handoff(ctx, &adb_dev);
        } else {
            self.show_ssh_workspace(ctx, p);
        }
    }
}
