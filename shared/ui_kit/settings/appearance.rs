impl LauncherApp {
    fn settings_appearance(
        &mut self,
        ui: &mut Ui,
        palette: &crate::theme::ThemePalette,
        actions: &mut SettingsActions,
    ) {
        // Base theme selection
        settings_card(ui, palette, |ui| {
            panel_title(
                ui,
                palette,
                &format!("{} Base theme", crate::lucide::PALETTE),
            );
            panel_help(
                ui,
                palette,
                "Choose the look of windows, panels and controls.",
            );

            // Theme Pills
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for &thm in ThemeMode::all() {
                    let is_active = self.theme == thm;
                    let (bg, fg) = if is_active {
                        (palette.accent, palette.accent_text)
                    } else {
                        (palette.bg_button, palette.text_secondary)
                    };
                    let btn = egui::Button::new(
                        RichText::new(format!("{} {}", thm.emoji(), thm.name()))
                            .size(10.5)
                            .strong()
                            .color(fg),
                    )
                    .fill(bg)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(999.0))
                    .min_size(egui::vec2(0.0, 24.0));
                    if ui.add(btn).clicked() {
                        actions.change_theme = Some(thm);
                    }
                }
            });
        });

        // Accent colour selection
        settings_card(ui, palette, |ui| {
            panel_title(
                ui,
                palette,
                &format!("{} Accent colour", crate::lucide::SPARKLES),
            );
            panel_help(
                ui,
                palette,
                "Choose the highlight colour for navigation, buttons and charts.",
            );

            // Follow System / GTK4 Accent Button
            let is_system_selected = self.custom_accent_color.as_deref() == Some("system")
                || self.custom_accent_color.as_deref() == Some("gtk4");
            let sys_bg = if is_system_selected {
                palette.accent
            } else {
                palette.bg_button
            };
            let sys_fg = if is_system_selected {
                palette.accent_text
            } else {
                palette.text_primary
            };
            let gtk4_color = crate::theme::current_gtk4_accent_color();
            let gtk4_hex = crate::theme::format_hex_color(gtk4_color);

            let system_label = format!(
                "{} Follow Desktop / GTK4 Accent (Live: {})",
                crate::lucide::MONITOR,
                gtk4_hex
            );
            let btn_sys = egui::Button::new(
                RichText::new(&system_label)
                    .size(11.0)
                    .strong()
                    .color(sys_fg),
            )
            .fill(sys_bg)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0))
            .wrap_mode(egui::TextWrapMode::Truncate);
            if ui
                .add_sized([ui.available_width(), 28.0], btn_sys)
                .hover_tip(format!(
                    "{system_label}\nAutomatically sync with the desktop accent colour."
                ))
                .clicked()
            {
                actions.change_accent = Some(Some("system".to_string()));
            }

            ui.label(
                RichText::new("Accent colours")
                    .size(10.5)
                    .strong()
                    .color(palette.text_muted),
            );
            // Keep swatches inside the body and stack them when two columns cannot fit.
            let presets = crate::theme::ACCENT_PRESETS;
            let swatch_columns = if ui.available_width() >= 410.0 { 2 } else { 1 };
            let swatch_width =
                (ui.available_width() - 8.0 * (swatch_columns - 1) as f32) / swatch_columns as f32;
            egui::Grid::new("accent_swatches_grid")
                .num_columns(swatch_columns)
                .spacing(egui::vec2(8.0, 6.0))
                .min_col_width(swatch_width)
                .max_col_width(swatch_width)
                .show(ui, |ui| {
                    for (i, p_set) in presets.iter().enumerate() {
                        let is_active = if let Some(ref c_str) = self.custom_accent_color {
                            c_str.eq_ignore_ascii_case(p_set.hex)
                        } else {
                            false
                        };

                        let bg_card = if is_active {
                            palette.accent_subtle
                        } else {
                            palette.bg_card
                        };
                        Frame::none()
                            .fill(bg_card)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                            .show(ui, |ui| {
                                ui.set_width((swatch_width - 20.0).max(0.0));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;

                                    // Color dot
                                    let (resp, painter) = ui.allocate_painter(
                                        egui::vec2(16.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    painter.circle_filled(resp.rect.center(), 7.0, p_set.color);
                                    if is_active {
                                        painter.circle_stroke(
                                            resp.rect.center(),
                                            7.0,
                                            Stroke::new(1.5_f32, Color32::WHITE),
                                        );
                                    }

                                    ui.vertical(|ui| {
                                        ui.set_width((ui.available_width() - 50.0).max(0.0));
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(p_set.name)
                                                    .size(11.0)
                                                    .strong()
                                                    .color(palette.text_primary),
                                            )
                                            .truncate(),
                                        )
                                        .hover_tip(p_set.name);
                                        ui.label(
                                            RichText::new(p_set.hex)
                                                .size(9.5)
                                                .monospace()
                                                .color(palette.text_muted),
                                        );
                                    });

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if is_active {
                                                ui.label(
                                                    RichText::new("✓")
                                                        .size(12.0)
                                                        .strong()
                                                        .color(palette.accent),
                                                );
                                            } else {
                                                let btn_apply = egui::Button::new(
                                                    RichText::new("Use")
                                                        .size(10.0)
                                                        .color(palette.text_secondary),
                                                )
                                                .fill(palette.bg_button)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(42.0, 20.0));
                                                if ui.add(btn_apply).clicked() {
                                                    actions.change_accent =
                                                        Some(Some(p_set.hex.to_string()));
                                                }
                                            }
                                        },
                                    );
                                });
                            });

                        if (i + 1) % swatch_columns == 0 {
                            ui.end_row();
                        }
                    }
                });
        });

        settings_card(ui, palette, |ui| {
            panel_title(ui, palette, "Custom accent");
            panel_help(
                ui,
                palette,
                "Enter a hex colour or restore the theme’s default accent.",
            );
            // Custom Hex input row
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("Custom Hex:")
                        .size(11.0)
                        .color(palette.text_secondary),
                );

                let te = egui::TextEdit::singleline(&mut self.settings_custom_hex_input)
                    .text_color(palette.text_secondary)
                    .hint_text(RichText::new("#3584e4").color(palette.text_muted))
                    .margin(egui::vec2(6.0, 4.0))
                    .min_size(egui::vec2(0.0, 26.0))
                    .desired_width(85.0)
                    .font(egui::TextStyle::Monospace);
                ui.add(te);

                let btn_apply_hex = egui::Button::new(
                    RichText::new("Apply")
                        .size(10.5)
                        .strong()
                        .color(palette.accent_text),
                )
                .fill(palette.accent)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(999.0))
                .min_size(egui::vec2(55.0, 22.0));
                if ui.add(btn_apply_hex).clicked() {
                    if let Some(_) = crate::theme::parse_hex_color(&self.settings_custom_hex_input)
                    {
                        let formatted = self.settings_custom_hex_input.trim().to_string();
                        actions.change_accent = Some(Some(formatted));
                    }
                }

                let btn_reset = egui::Button::new(
                    RichText::new("Reset to Theme Default")
                        .size(10.5)
                        .color(palette.text_muted),
                )
                .fill(palette.bg_button)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(999.0))
                .min_size(egui::vec2(140.0, 22.0));
                if ui
                    .add(btn_reset)
                    .hover_tip("Clear custom accent and restore the native theme palette")
                    .clicked()
                {
                    actions.change_accent = Some(None);
                }
            });

            // Live Component Preview Box
            Frame::none()
                .fill(palette.bg_input)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("LIVE PREVIEW:")
                                .size(9.5)
                                .monospace()
                                .strong()
                                .color(palette.text_muted),
                        );
                        ui.add_space(6.0);

                        // Chip
                        Frame::none()
                            .fill(palette.accent_subtle)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(999.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("● 8080 Active")
                                        .size(10.0)
                                        .strong()
                                        .color(palette.accent),
                                );
                            });

                        ui.add_space(4.0);

                        // Button
                        let btn_demo = egui::Button::new(
                            RichText::new("Action Button")
                                .size(10.5)
                                .strong()
                                .color(palette.accent_text),
                        )
                        .fill(palette.accent)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(999.0))
                        .min_size(egui::vec2(85.0, 22.0));
                        ui.add(btn_demo);

                        ui.add_space(4.0);

                        // Sparkline preview
                        let demo_pts = [15.0_f32, 22.0, 48.0, 35.0, 60.0, 42.0, 85.0, 70.0];
                        draw_core_waveform(ui, 70.0, 20.0, &demo_pts, palette.accent);
                    });
                });
        });
    }
}
