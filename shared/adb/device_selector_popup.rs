#[allow(dead_code)]
impl LauncherApp {
    // ═════════════════════════════════════════════════════════════════════════
    // ADD DEVICE TYPE SELECTOR MODAL (SSH PC vs Android ADB)
    // ═════════════════════════════════════════════════════════════════════════
    pub fn render_add_device_selector_modal(&mut self, ctx: &egui::Context) {
        if !self.add_device_selector_modal_open {
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.add_device_selector_modal_open = false;
            return;
        }

        let p = self.palette();
        let screen = ctx.screen_rect();
        let modal_w = 560.0_f32.min((screen.width() - 80.0).max(0.0));
        let compact = screen.height() < 420.0;
        let option_height = if compact { 82.0 } else { 100.0 };

        // 1. Semi-transparent backdrop overlay with click-outside dismissal
        let dialog_id = egui::Id::new("add_device_selector_dialog");
        let bg_resp = crate::modals::modal_backdrop(ctx, dialog_id);
        if bg_resp.clicked() {
            self.add_device_selector_modal_open = false;
        }

        egui::Window::new("Add Connection or Device")
            .id(dialog_id)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .current_pos(screen.center())
            .pivot(Align2::CENTER_CENTER)
            .min_width(modal_w)
            .max_width(modal_w)
            .frame(
                Frame::none()
                    .fill(Color32::from_rgb(16, 17, 24))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                    .rounding(Rounding::same(18.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 14.0),
                        blur: 32.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(180),
                    })
                    .inner_margin(egui::Margin::symmetric(20.0, if compact { 12.0 } else { 18.0 })),
            )
            .show(ctx, |ui| {
                // Header
                ui.horizontal(|ui| {
                    Frame::none()
                        .fill(p.accent_subtle)
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(crate::lucide::PLUS).size(14.0).color(p.accent));
                        });
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Add Connection or Device").size(15.0).strong().color(p.text_primary));
                        ui.label(RichText::new("Choose the connection target type to configure").size(11.0).color(p.text_muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn_close = egui::Button::new(RichText::new(crate::lucide::X).size(12.0).color(p.text_muted))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(999.0))
                            .min_size(Vec2::splat(26.0));
                        if ui.add(btn_close).hover_tip("Close dialog (Esc)").clicked() {
                            self.add_device_selector_modal_open = false;
                        }
                    });
                });

                ui.add_space(if compact { 8.0 } else { 14.0 });

                // Option 1: SSH Remote PC
                let mut choose_ssh = false;
                let (ssh_rect, ssh_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), option_height), egui::Sense::click());
                if ssh_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let ssh_hover = ssh_resp.hovered();
                let ssh_bg = if ssh_hover { Color32::from_rgb(22, 26, 38) } else { Color32::from_rgb(14, 16, 23) };
                let ssh_border = if ssh_hover { p.accent } else { Color32::from_rgb(34, 38, 54) };

                ui.painter().rect(ssh_rect, Rounding::same(12.0), ssh_bg, Stroke::new(1.0_f32, ssh_border));

                {
                    // The card was already reserved above; do not advance the parent cursor again.
                    let mut card_ui = ui.new_child(egui::UiBuilder::new().max_rect(ssh_rect.shrink(12.0)));
                    card_ui.set_clip_rect(ssh_rect.shrink(12.0));
                    let ui = &mut card_ui;
                    ui.style_mut().interaction.selectable_labels = false;
                    ui.horizontal(|ui| {
                        Frame::none()
                            .fill(p.accent_subtle)
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 14.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(crate::lucide::SERVER).size(22.0).color(p.accent));
                            });
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 32.0).max(100.0));
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("SSH Remote PC / Server").size(13.5).strong().color(p.text_primary));
                                ui.label(RichText::new("Linux • Unix • Cloud").size(9.5).monospace().color(p.accent));
                            });
                            ui.add_space(3.0);
                            ui.label(RichText::new("Connect via SSH protocol to manage Linux servers, systemd units, custom bash scripts, terminal sessions, and live sensors telemetry.")
                                .size(10.5).color(p.text_muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let arrow_col = if ssh_hover { p.accent } else { p.text_muted.gamma_multiply(0.6) };
                            ui.label(RichText::new(crate::lucide::CHEVRON_RIGHT).size(16.0).color(arrow_col));
                        });
                    });
                }
                if ssh_resp.clicked() {
                    choose_ssh = true;
                }

                ui.add_space(12.0);

                // Option 2: Android / ADB Device
                let mut choose_adb = false;
                let (adb_rect, adb_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), option_height), egui::Sense::click());
                if adb_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let adb_hover = adb_resp.hovered();
                let adb_bg = if adb_hover { Color32::from_rgb(22, 26, 38) } else { Color32::from_rgb(14, 16, 23) };
                let adb_border = if adb_hover { Color32::from_rgb(56, 189, 248) } else { Color32::from_rgb(34, 38, 54) };

                ui.painter().rect(adb_rect, Rounding::same(12.0), adb_bg, Stroke::new(1.0_f32, adb_border));

                {
                    // The card was already reserved above; do not advance the parent cursor again.
                    let mut card_ui = ui.new_child(egui::UiBuilder::new().max_rect(adb_rect.shrink(12.0)));
                    card_ui.set_clip_rect(adb_rect.shrink(12.0));
                    let ui = &mut card_ui;
                    ui.style_mut().interaction.selectable_labels = false;
                    ui.horizontal(|ui| {
                        Frame::none()
                            .fill(Color32::from_rgb(14, 40, 58))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 14.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(crate::lucide::SMARTPHONE).size(22.0).color(Color32::from_rgb(56, 189, 248)));
                            });
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 32.0).max(100.0));
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Android / ADB Device").size(13.5).strong().color(p.text_primary));
                                ui.label(RichText::new("USB & Wireless ADB").size(9.5).monospace().color(Color32::from_rgb(56, 189, 248)));
                            });
                            ui.add_space(3.0);
                            ui.label(RichText::new("Full Android control suite: screen mirroring, clipboard, terminal, files, and recovery tools in DroidM.")
                                .size(10.5).color(p.text_muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let arrow_col = if adb_hover { Color32::from_rgb(56, 189, 248) } else { p.text_muted.gamma_multiply(0.6) };
                            ui.label(RichText::new(crate::lucide::CHEVRON_RIGHT).size(16.0).color(arrow_col));
                        });
                    });
                }
                if adb_resp.clicked() {
                    choose_adb = true;
                }

                ui.add_space(4.0);

                if choose_ssh {
                    self.add_device_selector_modal_open = false;
                    self.ssh_host_modal.open_add();
                } else if choose_adb {
                    self.add_device_selector_modal_open = false;
                    self.adb_add_modal_open = true;
                    self.start_adb_setup(ctx);
                }
            });
    }
}
