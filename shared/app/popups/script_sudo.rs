impl LauncherApp {
    fn show_script_sudo_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        if let Some((script, host_id, password)) = render_sudo_modal(ctx, &mut self.sudo_modal, p) {
            self.sudo_modal.close();
            self.start_script_execution(&script, host_id.as_deref(), Some(&password));
        }
    }
}
