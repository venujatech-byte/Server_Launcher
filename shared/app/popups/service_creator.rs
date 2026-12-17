impl LauncherApp {
    fn show_service_creator_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        if let Some(service_def) = render_new_service_modal(ctx, &mut self.systemd_modal, p) {
            self.systemd_modal.open = false;
            let host = self.ssh_hosts.iter().find(|host| host.id == self.selected_machine).cloned();
            if self.selected_machine == "local" || host.is_some() {
                self.queue_systemd_action(PendingSudoAction::CreateService { def: service_def }, host.as_ref(), None);
            }
        }
    }
}
