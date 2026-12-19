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
    Background,
    StopAndExit,
    KeepRunningAndExit,
}

pub fn render_close_confirmation_modal(
    ctx: &Context,
    open: &mut bool,
    running_servers: &[(String, Option<u16>, Option<u32>)],
    tasks: &[String],
    tray_available: bool,
    can_exit: bool,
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
    let modal_w = 400.0_f32.min(screen.width() - 56.0).max(220.0);

    let dialog_id = egui::Id::new("exit_confirmation_modal_compact");
    modal_backdrop(ctx, dialog_id);
    Window::new("Close Server Launcher")
        .title_bar(false)
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut is_open)
        .collapsible(false).resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .default_size(egui::vec2(modal_w, 0.0))
        .min_width(modal_w).max_width(modal_w)
        .max_height((screen.height() - 48.0).max(180.0))
        .frame(egui::Frame::none().fill(palette.bg_card)
            .stroke(Stroke::NONE).rounding(Rounding::same(14.0))
            .shadow(egui::epaint::Shadow { offset: egui::vec2(0.0, 4.0), blur: 16.0, spread: 0.0, color: Color32::from_black_alpha(120) })
            .inner_margin(egui::Margin::same(18.0)))
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.set_width(modal_w);
            ui.vertical(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    egui::Frame::none().fill(palette.warning_subtle).rounding(8.0).inner_margin(7.0).show(ui, |ui| {
                        ui.label(RichText::new(crate::lucide::ALERT_TRIANGLE).size(15.0).color(palette.warning));
                    });
                    ui.label(RichText::new("Close Server Launcher").size(15.0).strong().color(palette.text_primary));
                    ui.add_space((ui.available_width() - 26.0 - ui.spacing().item_spacing.x).max(0.0));
                    if ui.add(egui::Button::new(RichText::new(crate::lucide::X).color(palette.text_muted))
                        .fill(palette.bg_button).stroke(Stroke::NONE).rounding(99.0).min_size(egui::vec2(26.0, 26.0))).clicked() {
                        choice = CloseConfirmChoice::Cancel;
                    }
                });
                ui.label(RichText::new(if can_exit {
                    "Keep running in the background to preserve active work. Exiting may interrupt tasks."
                } else {
                    "Your remote desktop or Logs windows are open. Hide the launcher to keep those windows running."
                }).size(12.0).color(palette.text_secondary));
                ui.add_space(4.0);
                // Running servers list
                if !running_servers.is_empty() || !tasks.is_empty() {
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
                                for task in tasks {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("●").size(10.0).color(palette.success));
                                        ui.label(RichText::new(task).size(12.0).color(palette.text_primary));
                                    });
                                }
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

                }
                ui.add_space(6.0);
                let background = if tray_available { "Hide to tray" } else { "Keep running (minimize)" };
                // A bare right-to-left layout takes all remaining vertical space.
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 34.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                    if ui.add(egui::Button::new(RichText::new(background).size(12.0).strong().color(palette.accent_text))
                        .fill(palette.accent).stroke(Stroke::NONE).rounding(9.0).min_size(egui::vec2(132.0, 32.0))).clicked() {
                        choice = CloseConfirmChoice::Background;
                    }
                    if crate::remote_desktop::ui_kit::secondary_button(ui, "Cancel", palette).clicked() {
                        choice = CloseConfirmChoice::Cancel;
                    }
                });
                if can_exit {
                    ui.add_space(4.0);
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(egui::Button::new(RichText::new(if running_servers.is_empty() { "Exit app" } else { "Exit (keep servers running)" }).color(palette.danger))
                            .fill(palette.bg_button).stroke(Stroke::NONE).rounding(8.0)).clicked() {
                            choice = CloseConfirmChoice::KeepRunningAndExit;
                        }
                        if !running_servers.is_empty() && ui.add(egui::Button::new(RichText::new("Stop servers & exit").color(palette.danger))
                            .fill(palette.danger_subtle).stroke(Stroke::NONE).rounding(8.0)).clicked() {
                            choice = CloseConfirmChoice::StopAndExit;
                        }
                    });
                } else {
                    ui.label(RichText::new("Exit is available after the viewer and Logs windows close.").size(11.0).color(palette.text_muted));
                }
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


#[cfg(test)]
#[test]
fn close_confirmation_stays_compact_with_running_servers() {
    let ctx = egui::Context::default();
    let palette = crate::theme::ThemeMode::Dark.palette();
    let servers = vec![
        ("Frontend".into(), Some(5173), Some(101)),
        ("Backend".into(), Some(5000), Some(102)),
    ];
    let mut open = true;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 640.0));
    for _ in 0..3 {
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
            render_close_confirmation_modal(ctx, &mut open, &servers, &[], true, true, &palette);
        });
    }
    let rect = ctx.memory(|memory| memory.area_rect(egui::Id::new("exit_confirmation_modal_compact"))).unwrap();
    assert!(rect.height() < 340.0, "close modal expanded to {:?}", rect);
    assert!(screen.contains_rect(rect), "close modal clipped: {:?}", rect);
}
