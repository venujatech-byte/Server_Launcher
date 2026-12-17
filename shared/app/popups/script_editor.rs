impl LauncherApp {
    fn show_script_editor_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        if let Some(script) = render_script_modal(ctx, &mut self.script_modal, p) {
            self.script_modal.open = false;
            if let Some(existing) = self.scripts.iter_mut().find(|s| s.id == script.id) {
                *existing = script.clone();
            } else {
                self.scripts.push(script.clone());
            }
            self.persist_config();
        }
    }
}
