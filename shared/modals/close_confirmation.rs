fn uuid_short() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{:x}", d.as_millis() % 0xffffff)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseConfirmChoice {
    None,
    Cancel,
    StopAndExit,
    KeepRunningAndExit,
}

pub fn render_close_confirmation_modal(
    ctx: &Context,
    open: &mut bool,
    running_servers: &[(String, Option<u16>, Option<u32>)],
    palette: &ThemePalette,
) -> CloseConfirmChoice {
    if !*open {
        return CloseConfirmChoice::None;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        *open = false;
        return CloseConfirmChoice::Cancel;
    }

    let mut choice = CloseConfirmChoice::None;
    let mut is_open = *open;

    let screen = ctx.screen_rect();
    let modal_w = 460.0_f32.min(screen.width() - 40.0).max(320.0);

    let dialog_id = egui::Id::new("exit_confirmation_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new("Exit Server Launcher").size(17.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut is_open)
        .collapsible(false).resizable(false)
        .default_pos(screen.center()).pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w).max_width(modal_w)
        .frame(egui::Frame::none().fill(palette.bg_card)
            .stroke(Stroke::NONE).rounding(Rounding::same(14.0))
            .shadow(egui::epaint::Shadow { offset: egui::vec2(0.0, 4.0), blur: 16.0, spread: 0.0, color: Color32::from_black_alpha(120) })
            .inner_margin(egui::Margin::same(18.0)))
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.vertical(|ui| {
                // Header with warning icon
                ui.horizontal(|ui| {
                    ui.label(RichText::new(crate::lucide::ALERT_TRIANGLE).size(16.0).color(palette.warning));
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Active Servers Still Running")
                                .size(13.0)
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.label(
                            RichText::new(format!(
                                "You have {} active server{} running.",
                                running_servers.len(),
                                if running_servers.len() == 1 { "" } else { "s" }
                            ))
                            .size(12.0)
                            .color(palette.text_muted),
                        );
                    });
                });

                ui.add_space(4.0);

                ui.label(
                    RichText::new("You can stop these servers or leave them running in the background.")
                        .size(12.5)
                        .color(palette.text_secondary),
                );

                ui.add_space(8.0);

                // Running servers list
                egui::Frame::none()
                    .fill(palette.bg_subtle)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, true])
                            .max_height(120.0)
                            .show(ui, |ui| {
                                for (name, port, pid) in running_servers {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("●").size(10.0).color(palette.success));
                                        ui.label(RichText::new(name).size(12.0).strong().color(palette.text_primary));
                                        if let Some(p) = port {
                                            if *p > 0 {
                                                ui.label(RichText::new(format!(":{}", p)).size(11.0).color(palette.accent));
                                            }
                                        }
                                        if let Some(id) = pid {
                                            ui.label(RichText::new(format!("(PID {})", id)).size(10.5).color(palette.text_muted));
                                        }
                                    });
                                }
                            });
                    });

                ui.add_space(6.0);

                // Action buttons: Cancel, Keep Running & Exit, Stop & Exit
                ui.horizontal(|ui| {
                    if ui.add(
                        egui::Button::new(RichText::new("Cancel").size(11.5).color(palette.text_secondary))
                            .min_size(egui::vec2(0.0, 28.0))
                            .fill(palette.bg_button)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(8.0))
                    ).clicked() {
                        choice = CloseConfirmChoice::Cancel;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_stop = egui::Button::new(
                            RichText::new(format!("{} Stop & Exit", crate::lucide::STOP)).size(12.0).strong().color(Color32::WHITE),
                        )
                        .fill(palette.danger)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(0.0, 28.0));

                        if ui.add(btn_stop).clicked() {
                            choice = CloseConfirmChoice::StopAndExit;
                        }

                        let btn_keep = egui::Button::new(
                            RichText::new("Keep Running & Exit").size(12.0).color(palette.text_primary),
                        )
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(0.0, 28.0));

                        if ui.add(btn_keep).hover_tip("Leave processes active in the background. Server Launcher will reconnect to them when reopened.").clicked() {
                            choice = CloseConfirmChoice::KeepRunningAndExit;
                        }
                    });
                });
            });
        });

    if !is_open && choice == CloseConfirmChoice::None {
        choice = CloseConfirmChoice::Cancel;
    }

    if choice != CloseConfirmChoice::None {
        *open = false;
    }

    choice
}
