fn delete_logs_popup(ui: &mut Ui, palette: &crate::theme::ThemePalette) {
    let delete = kit::destructive_button(ui, "Delete saved logs", palette);
    let popup = delete.id.with("confirm_delete");
    if delete.clicked() {
        ui.memory_mut(|memory| memory.open_popup(popup));
    }
    egui::popup::popup_below_widget(
        ui, popup, &delete, egui::popup::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.label("Delete all saved log files?");
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    ui.memory_mut(|memory| memory.close_popup());
                }
                if ui.button(RichText::new("Delete").color(palette.danger)).clicked() {
                    crate::launcher_logs::clear(true);
                    ui.memory_mut(|memory| memory.close_popup());
                }
            });
        },
    );
}
