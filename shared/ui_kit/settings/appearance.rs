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

            let columns = if ui.available_width() >= 450.0 { 3 } else if ui.available_width() >= 280.0 { 2 } else { 1 };
            let width = (ui.available_width() - 6.0 * (columns - 1) as f32) / columns as f32;
            egui::Grid::new("settings_theme_choices")
                .num_columns(columns)
                .spacing(egui::vec2(6.0, 6.0))
                .show(ui, |ui| {
                    for (index, &thm) in ThemeMode::all().iter().enumerate() {
                        let active = self.theme == thm;
                        let button = egui::Button::new(
                            RichText::new(format!("{} {}", thm.emoji(), thm.name()))
                                .size(11.0)
                                .color(if active { palette.accent_text } else { palette.text_primary }),
                        )
                        .fill(if active { palette.accent } else { palette.bg_button })
                        .stroke(Stroke::NONE)
                        .rounding(8.0)
                        .wrap_mode(egui::TextWrapMode::Truncate);
                        if ui.add_sized([width, 30.0], button).hover_tip(thm.name()).clicked() {
                            actions.change_theme = Some(thm);
                        }
                        if (index + 1) % columns == 0 {
                            ui.end_row();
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
                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(swatch_width, 46.0),
                            egui::Sense::click(),
                        );
                        response.widget_info(|| egui::WidgetInfo::selected(
                            egui::WidgetType::Button, ui.is_enabled(), is_active, p_set.name,
                        ));
                        let painter = ui.painter_at(rect);
                        painter.rect_filled(rect, 9.0, if response.hovered() && !is_active { palette.bg_card_hover } else { bg_card });
                        let center = egui::pos2(rect.left() + 17.0, rect.center().y);
                        painter.circle_filled(center, 7.0, p_set.color);
                        if is_active {
                            painter.circle_stroke(center, 7.0, Stroke::new(1.5_f32, palette.text_primary));
                        }
                        painter.text(
                            egui::pos2(rect.left() + 32.0, rect.top() + 13.0),
                            egui::Align2::LEFT_CENTER, p_set.name,
                            egui::FontId::proportional(11.5), palette.text_primary,
                        );
                        painter.text(
                            egui::pos2(rect.left() + 32.0, rect.bottom() - 12.0),
                            egui::Align2::LEFT_CENTER, p_set.hex,
                            egui::FontId::monospace(10.0), palette.text_muted,
                        );
                        if is_active {
                            painter.text(
                                egui::pos2(rect.right() - 16.0, rect.center().y),
                                egui::Align2::CENTER_CENTER, crate::lucide::CHECK,
                                egui::FontId::proportional(13.0), palette.accent,
                            );
                        }
                        kit::focus_ring(ui, palette, &response, rect, 9.0);
                        let response = response.hover_tip(p_set.name);
                        if response.clicked()
                            || (response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))) {
                            actions.change_accent = Some(Some(p_set.hex.to_owned()));
                        }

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
                    RichText::new("Hex colour")
                        .size(11.0)
                        .color(palette.text_secondary),
                );

                let te = egui::TextEdit::singleline(&mut self.settings_custom_hex_input)
                    .text_color(palette.text_secondary)
                    .hint_text(RichText::new("#3584e4").color(palette.text_muted))
                    .margin(egui::vec2(6.0, 4.0))
                    .min_size(egui::vec2(0.0, 28.0))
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
                .min_size(egui::vec2(64.0, 28.0));
                let parsed = crate::theme::parse_hex_color(&self.settings_custom_hex_input);
                if ui.add_enabled(parsed.is_some(), btn_apply_hex).clicked() {
                    actions.change_accent = Some(Some(self.settings_custom_hex_input.trim().to_owned()));
                }

                let btn_reset = egui::Button::new(
                    RichText::new("Reset to Theme Default")
                        .size(10.5)
                        .color(palette.text_muted),
                )
                .fill(palette.bg_button)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(999.0))
                .min_size(egui::vec2(140.0, 28.0));
                if ui
                    .add(btn_reset)
                    .hover_tip("Clear custom accent and restore the native theme palette")
                    .clicked()
                {
                    actions.change_accent = Some(None);
                }
            });

            // Live Component Preview Box
            let preview_width = ui.available_width();
            Frame::none()
                .fill(palette.bg_input)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width((preview_width - 24.0).max(0.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Preview")
                                .size(9.5)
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
