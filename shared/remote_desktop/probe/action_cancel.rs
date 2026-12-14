fn confirm_action_cancel(
    ctx: &egui::Context,
    confirmation_id: egui::Id,
    palette: &crate::theme::ThemePalette,
    screen: egui::Rect,
    mut confirmation: Option<bool>,
    running: bool,
) -> (bool, bool) {
    let mut cancel = false;
    let mut cancel_after_step = false;
    if let Some(after_step) = confirmation {
        let title = if after_step { "Cancel after this step?" } else { "Close the action window?" };
        dialog_window(title, confirmation_id, palette, screen)
            .default_width(310.0)
            .min_width(240.0)
            .max_width(330.0)
            .frame(card_frame(palette, 1, 12.0))
            .show(ctx, |ui| {
                apply_dialog_style(ui, palette);
                ui.strong(title);
                ui.label(if after_step {
                    "The current command will finish. Any remaining steps will be skipped."
                } else {
                    "This closes the review and discards the output shown in this window."
                });
                ui.horizontal_wrapped(|ui| {
                    if kit::secondary_button(ui, "Keep open", palette).clicked() {
                        confirmation = None;
                    }
                    let label = if after_step { "Confirm cancellation" } else { "Close window" };
                    if kit::destructive_button(ui, label, palette).clicked() {
                        confirmation = None;
                        cancel_after_step = after_step && running;
                        cancel = !running;
                    }
                });
            });
    }
    ctx.data_mut(|data| match confirmation {
        Some(after_step) => data.insert_temp(confirmation_id, after_step),
        None => data.remove::<bool>(confirmation_id),
    });
    (cancel, cancel_after_step)
}
