impl LauncherApp {
    fn show_saved_command_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        if let Some(cmd) = render_command_modal(ctx, &mut self.command_modal, p) {
            self.command_modal.open = false;
            if let Some(existing) = self.saved_commands.iter_mut().find(|c| c.id == cmd.id) {
                *existing = cmd.clone();
            } else {
                self.saved_commands.push(cmd.clone());
            }
            self.command_catalog_view = None;
            self.persist_config();
        }
    }
}
