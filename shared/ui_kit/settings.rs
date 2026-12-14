use super::*;
use crate::remote_desktop::ui_kit as kit;

include!("backup.rs");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Autostart,
    Security,
    Backup,
    Shortcuts,
    RemoteDesktop,
    Logs,
    About,
}

impl SettingsTab {
    pub fn label(&self) -> &'static str {
        match self {
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Autostart => "Startup",
            SettingsTab::Security => "Security",
            SettingsTab::Backup => "Data & Backup",
            SettingsTab::Shortcuts => "Shortcuts",
            SettingsTab::RemoteDesktop => "Remote Desktop",
            SettingsTab::Logs => "Logs",
            SettingsTab::About => "About",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            SettingsTab::Appearance => crate::lucide::PALETTE,
            SettingsTab::Autostart => crate::lucide::ROCKET,
            SettingsTab::Security => crate::lucide::SHIELD,
            SettingsTab::Backup => crate::lucide::PACKAGE,
            SettingsTab::Shortcuts => crate::lucide::KEYBOARD,
            SettingsTab::RemoteDesktop => crate::lucide::MONITOR,
            SettingsTab::Logs => crate::lucide::FILE_TEXT,
            SettingsTab::About => crate::lucide::INFO,
        }
    }
}

fn settings_card(ui: &mut Ui, palette: &crate::theme::ThemePalette, contents: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    Frame::none()
        .fill(palette.bg_subtle)
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(14.0))
        .show(ui, |ui| {
            ui.set_width((width - 28.0).max(0.0));
            contents(ui);
        });
}

fn setting_row(
    ui: &mut Ui,
    palette: &crate::theme::ThemePalette,
    label: &str,
    help: &str,
    control: impl FnOnce(&mut Ui, &str),
) {
    control(ui, label);
    ui.label(RichText::new(help).size(10.5).color(palette.text_muted));
}

fn settings_nav(
    ui: &mut Ui,
    palette: &crate::theme::ThemePalette,
    active: &mut SettingsTab,
    rail_width: Option<f32>,
) {
    for (heading, tabs) in [
        ("General", &[SettingsTab::Appearance, SettingsTab::Autostart][..]),
        ("Preferences", &[SettingsTab::Security, SettingsTab::Backup, SettingsTab::RemoteDesktop, SettingsTab::Shortcuts][..]),
        ("Support", &[SettingsTab::Logs, SettingsTab::About][..]),
    ] {
        if rail_width.is_some() {
            ui.add_space(4.0);
            ui.label(RichText::new(heading).size(10.5).color(palette.text_muted));
        }
        for &tab in tabs {
            let button = egui::Button::new(
                RichText::new(format!("{}   {}", tab.icon(), tab.label()))
                    .size(11.5)
                    .color(if *active == tab { palette.accent_text } else { palette.text_primary }),
            )
            .fill(if *active == tab { palette.accent } else { palette.bg_button })
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(7.0))
            .min_size(egui::vec2(rail_width.unwrap_or(0.0), 27.0));
            if ui.add(button).clicked() {
                *active = tab;
            }
        }
    }
}



impl LauncherApp {
    pub(in crate::app) fn render_sudo_popup(
        &mut self,
        ctx: &Context,
        palette: &crate::theme::ThemePalette,
    ) {
        if !self.sudo_popup.open {
            return;
        }

        let unlock = WINDOWS_EDITION && matches!(
            self.sudo_popup.pending,
            Some(PendingSudoAction::UnlockSensorAccess)
        );
        let title = if unlock {
            "Unlock hardware sensors"
        } else {
            "Administrator Authentication"
        };
        let mut is_open = self.sudo_popup.open;
        let mut submit = false;
        let mut cancel = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let busy = self.sudo_popup.pending.as_ref().is_some_and(|action| {
            self.systemd_actions_in_flight
                .lock()
                .unwrap()
                .contains(&action.key(self.sudo_popup.host_id.as_deref()))
        });
        let screen = ctx.screen_rect();
        let window_id = egui::Id::new("sudo_auth_modal_dialog");
        let drag_offset = ctx
            .data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset")))
            .unwrap_or_default();
        crate::modals::modal_backdrop(ctx, window_id);
        egui::Window::new(title)
            .id(window_id)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .current_pos(screen.center() + drag_offset)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_width(420.0_f32.min((screen.width() - 48.0).max(0.0)))
            .frame(
                egui::Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .rounding(Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 8.0),
                        blur: 24.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(160),
                    })
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0)),
            )
            .show(ctx, |ui| {
                crate::modals::render_modal_titlebar(ui, title, &mut is_open);
                ui.add_space(8.0);
                ui.add_space(4.0);

                if let Some(pending) = &self.sudo_popup.pending {
                    match pending {
                        PendingSudoAction::UnlockSensorAccess if WINDOWS_EDITION => {
                            ui.label(RichText::new("Read protected hardware metrics").size(15.0).strong().color(palette.text_primary));
                            ui.label(RichText::new("CPU package power, Intel GPU counters, and RAM module details depend on hardware support.").size(12.0).color(palette.text_secondary));
                        }
                        PendingSudoAction::UnlockSensorAccess => {}
                        PendingSudoAction::SetChargeLimit { battery, limit } => { ui.label(format!("Set battery {} charge limit to {}% on the selected host.", battery, limit)); }
                        PendingSudoAction::ServiceAction { unit, action, .. } => {
                            let act_color = match *action {
                                "start" => palette.success,
                                "stop" => palette.danger,
                                _ => palette.accent,
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Action:").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(action.to_uppercase()).size(12.0).strong().color(act_color));
                                ui.label(RichText::new("on unit").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(unit).size(12.0).strong().color(palette.text_primary));
                            });
                        }
                        PendingSudoAction::CreateService { def } => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Create service:").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(&def.name).size(12.0).strong().color(palette.text_primary));
                            });
                        }
                        PendingSudoAction::SaveUnitFile { path, .. } | PendingSudoAction::CreateDropIn { path, .. } | PendingSudoAction::ReadUnitFile { path, .. } => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Access unit file:").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(path).size(12.0).strong().color(palette.text_primary));
                            });
                        }
                        PendingSudoAction::ReadJournal { unit, .. } | PendingSudoAction::QueryEnabled { unit, .. } | PendingSudoAction::InspectUnit { unit, .. } => {
                            ui.label(RichText::new(format!("Read protected service data: {}", unit)).size(12.0).color(palette.text_primary));
                        }
                        PendingSudoAction::DeleteDropIn { path, .. } => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Delete system drop-in:").size(12.0).color(palette.text_secondary));
                                ui.label(RichText::new(path).size(12.0).strong().color(palette.danger));
                            });
                        }
                    }
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Administrator access is required on {}. Enter its sudo password:", self.sudo_popup.host_id.as_ref().and_then(|id| self.ssh_hosts.iter().find(|host| &host.id == id)).map(|host| host.name.as_str()).unwrap_or("this computer")))
                        .size(11.0)
                        .color(palette.text_muted),
                );

                ui.add_space(6.0);

                if let Some(err) = &self.sudo_popup.error {
                    Frame::none()
                        .fill(palette.bg_subtle)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(err).size(11.0).color(palette.danger));
                        });
                    ui.add_space(6.0);
                }

                ui.vertical(|ui| {
                    ui.label(RichText::new("Password").size(12.0).strong().color(palette.text_primary));
                    let edit = egui::TextEdit::singleline(&mut self.sudo_popup.password_input)
                        .password(true)
                        .hint_text("Enter sudo password")
                        .desired_width(ui.available_width());
                    let resp = ui.add_enabled(!busy, edit);
                    if self.sudo_popup.just_opened {
                        resp.request_focus();
                        self.sudo_popup.just_opened = false;
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                });

                ui.add_space(6.0);
                ui.add_enabled(!busy, egui::Checkbox::new(&mut self.sudo_popup.remember_password, "Remember for this session"));

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(
                        egui::Button::new(RichText::new("Cancel").size(11.5).color(palette.text_secondary))
                            .fill(palette.bg_button)
                            .rounding(Rounding::same(4.0)),
                    ).clicked() {
                        cancel = true;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if busy { "Checking…" } else if unlock { "Unlock sensors" } else { "Authenticate" };
                        let btn_auth = egui::Button::new(RichText::new(label).size(11.5).strong().color(palette.accent_text))
                            .fill(palette.accent)
                            .rounding(Rounding::same(7.0))
                            .min_size(egui::vec2(0.0, 28.0));
                        if ui.add_enabled(!busy && !self.sudo_popup.password_input.is_empty(), btn_auth).clicked() {
                            submit = true;
                        }
                        if busy { ui.spinner(); }
                    });
                });
            });

        if cancel || !is_open {
            self.sudo_popup.open = false;
            self.sudo_popup.pending = None;
            self.sudo_popup.host_id = None;
            self.sudo_popup.error = None;
            self.sudo_popup.password_input.clear();
        } else if submit && !busy {
            if let Some(pending) = self.sudo_popup.pending.clone() {
                self.execute_pending_sudo_action(pending);
            }
        }
    }

    // ═════════════════════════════════════════════════════════════════════════
    // SETTINGS MODAL: Themes, Boot Autostart, Server Import/Export, Shortcuts
    // ═════════════════════════════════════════════════════════════════════════
    pub(in crate::app) fn render_settings_modal(
        &mut self,
        ctx: &Context,
        palette: &crate::theme::ThemePalette,
    ) {
        if !self.settings_modal_open {
            self.backup_ui = BackupUiState::default();
            return;
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.settings_modal_open = false;
            self.backup_ui = BackupUiState::default();
            return;
        }

        let mut is_open = self.settings_modal_open;
        let screen = ctx.screen_rect();
        let modal_w = 760.0_f32.min((screen.width() - 48.0).max(0.0));
        let modal_h = 590.0_f32.min((screen.height() - 56.0).max(0.0));

        let mut change_theme: Option<ThemeMode> = None;
        let mut change_accent: Option<Option<String>> = None;
        let mut toggle_boot = false;
        let mut do_import = false;
        let mut do_export = false;
        let mut close_requested = false;

        let window_id = egui::Id::new("settings_modal_dialog");
        crate::modals::modal_backdrop(ctx, window_id);
        egui::Window::new("Settings & Preferences")
            .id(window_id)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(true)
            .default_pos(screen.center())
            .pivot(egui::Align2::CENTER_CENTER)
            .min_width(modal_w)
            .max_width(modal_w)
            .fixed_size(egui::vec2(modal_w, modal_h))
            .frame(
                egui::Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(18.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 12.0),
                        blur: 32.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(180),
                    })
                    .inner_margin(egui::Margin::symmetric(18.0, 16.0)),
            )
            .show(ctx, |ui| {
                *ui.visuals_mut() = palette.egui_visuals();
                ui.set_width(modal_w);
                ui.set_min_height(modal_h);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
                ui.spacing_mut().interact_size.y = 26.0;
                kit::apply_text_styles(ui);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
                // Header with Modal Icon Pill, Title & Close Button
                ui.horizontal(|ui| {
                    ui.set_height(38.0);
                    ui.set_min_height(38.0);
                    Frame::none()
                        .fill(palette.accent_subtle)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(crate::lucide::SETTINGS).size(14.0).color(palette.accent));
                        });
                    ui.add_space(4.0);
                    let title_width = (ui.available_width() - 34.0).max(0.0);
                    ui.allocate_ui_with_layout(egui::vec2(title_width, 38.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new("Settings & Preferences").size(15.0).strong().color(palette.text_primary)).truncate());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_close = egui::Button::new(RichText::new(crate::lucide::X).size(12.0).color(palette.text_muted))
                            .fill(palette.bg_button)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(999.0))
                            .min_size(egui::vec2(26.0, 26.0));
                        if ui.add(btn_close).hover_tip("Close settings (Esc)").clicked() {
                            close_requested = true;
                        }
                    });
                });

                ui.add_space(10.0);

                let wide = ui.available_width() >= 530.0;
                if !wide {
                    ScrollArea::horizontal().id_salt("settings_nav_compact").show(ui, |ui| {
                        ui.horizontal(|ui| settings_nav(ui, palette, &mut self.settings_active_tab, None));
                    });
                    ui.add_space(6.0);
                }

                let height = (ui.available_height() - 37.0).max(0.0);
                ui.horizontal_top(|ui| {
                    if wide {
                        ui.allocate_ui_with_layout(
                            egui::vec2(150.0, height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(150.0);
                                ScrollArea::vertical().id_salt("settings_nav_rail").max_height(height)
                                    .show(ui, |ui| settings_nav(ui, palette, &mut self.settings_active_tab, Some(142.0)));
                            },
                        );
                    }

                    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), height));
                    let mut body = ui.new_child(egui::UiBuilder::new()
                        .id_salt("settings_body")
                        .max_rect(rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)));
                    body.set_clip_rect(ui.clip_rect().intersect(rect));
                    body.spacing_mut().scroll.floating = true;
                    ScrollArea::vertical()
                        .id_salt(("settings_tab_content_scroll", self.settings_active_tab.label()))
                        .auto_shrink([false, false])
                        .max_height(height)
                        .show(&mut body, |ui| {
                            ui.spacing_mut().item_spacing.y = 8.0;

                        match self.settings_active_tab {
                            SettingsTab::Appearance => {
                                // Base theme selection
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new(format!("{} Base theme", crate::lucide::PALETTE)).size(13.0).strong().color(palette.text_primary));

                                        ui.add_space(2.0);
                                        ui.label(RichText::new("Choose a theme for the app.").size(10.5).color(palette.text_muted));
                                        ui.add_space(8.0);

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
                                                let btn = egui::Button::new(RichText::new(format!("{} {}", thm.emoji(), thm.name())).size(10.5).strong().color(fg))
                                                    .fill(bg)
                                                    .stroke(Stroke::NONE)
                                                    .rounding(Rounding::same(999.0))
                                                    .min_size(egui::vec2(0.0, 24.0));
                                                if ui.add(btn).clicked() {
                                                    change_theme = Some(thm);
                                                }
                                            }
                                        });
                                    });

                                // Accent colour selection
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new(format!("{} Accent colour", crate::lucide::SPARKLES)).size(13.0).strong().color(palette.text_primary));

                                        ui.add_space(2.0);
                                        ui.label(RichText::new("Choose the highlight colour for navigation, buttons and charts.").size(10.5).color(palette.text_muted));
                                        ui.add_space(10.0);

                                        // Follow System / GTK4 Accent Button
                                        let is_system_selected = self.custom_accent_color.as_deref() == Some("system")
                                            || self.custom_accent_color.as_deref() == Some("gtk4");
                                        let sys_bg = if is_system_selected { palette.accent } else { palette.bg_button };
                                        let sys_fg = if is_system_selected { palette.accent_text } else { palette.text_primary };
                                        let gtk4_color = crate::theme::current_gtk4_accent_color();
                                        let gtk4_hex = crate::theme::format_hex_color(gtk4_color);

                                        let btn_sys = egui::Button::new(
                                            RichText::new(format!("{} Follow Desktop / GTK4 Accent (Live: {})", crate::lucide::MONITOR, gtk4_hex))
                                                .size(11.0)
                                                .strong()
                                                .color(sys_fg),
                                        )
                                        .fill(sys_bg)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(999.0))
                                        .min_size(egui::vec2(ui.available_width(), 28.0));

                                        if ui.add(btn_sys).hover_tip("Automatically sync with desktop GNOME/GTK4 accent color in real-time").clicked() {
                                            change_accent = Some(Some("system".to_string()));
                                        }

                                        ui.add_space(8.0);
                                        ui.label(RichText::new("Accent colours").size(10.0).monospace().strong().color(palette.text_muted));
                                        ui.add_space(6.0);

                                        // Keep swatches inside the body and stack them when two columns cannot fit.
                                        let presets = crate::theme::ACCENT_PRESETS;
                                        let swatch_columns = if ui.available_width() >= 440.0 { 2 } else { 1 };
                                        let swatch_width = (ui.available_width() - 8.0 * (swatch_columns - 1) as f32) / swatch_columns as f32;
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
                                                    let border_stroke = if is_active {
                                                        Stroke::new(1.5_f32, p_set.color)
                                                    } else {
                                                        Stroke::NONE
                                                    };

                                                    let swatch = Frame::none()
                                                        .fill(bg_card)
                                                        .stroke(Stroke::NONE)
                                                        .rounding(Rounding::same(8.0))
                                                        .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                                                        .show(ui, |ui| {
                                                            ui.set_width((swatch_width - 20.0).max(0.0));
                                                            ui.horizontal(|ui| {
                                                                ui.spacing_mut().item_spacing.x = 8.0;

                                                                // Color dot
                                                                let (resp, painter) = ui.allocate_painter(egui::vec2(16.0, 16.0), egui::Sense::hover());
                                                                painter.circle_filled(resp.rect.center(), 7.0, p_set.color);
                                                                if is_active {
                                                                    painter.circle_stroke(resp.rect.center(), 7.0, Stroke::new(1.5_f32, Color32::WHITE));
                                                                }

                                                                ui.vertical(|ui| {
                                                                    ui.set_width((ui.available_width() - 50.0).max(0.0));
                                                                    ui.add(egui::Label::new(RichText::new(p_set.name).size(11.0).strong().color(palette.text_primary)).truncate()).hover_tip(p_set.name);
                                                                    ui.label(RichText::new(p_set.hex).size(9.5).monospace().color(palette.text_muted));
                                                                });

                                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                    if is_active {
                                                                        ui.label(RichText::new("✓").size(12.0).strong().color(palette.accent));
                                                                    } else {
                                                                        let btn_apply = egui::Button::new(RichText::new("Use").size(10.0).color(palette.text_secondary))
                                                                            .fill(palette.bg_button)
                                                                            .stroke(Stroke::NONE)
                                                                            .rounding(Rounding::same(999.0))
                                                                            .min_size(egui::vec2(42.0, 20.0));
                                                                        if ui.add(btn_apply).clicked() {
                                                                            change_accent = Some(Some(p_set.hex.to_string()));
                                                                        }
                                                                    }
                                                                });
                                                            });
                                                        });

                                                    if is_active {
                                                        ui.painter().rect_stroke(swatch.response.rect.shrink(0.75), Rounding::same(8.0), border_stroke);
                                                    }
                                                    if (i + 1) % swatch_columns == 0 {
                                                        ui.end_row();
                                                    }
                                                }
                                            });

                                        ui.add_space(8.0);

                                        // Custom Hex input row
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.label(RichText::new("Custom Hex:").size(11.0).color(palette.text_secondary));

                                            let te = egui::TextEdit::singleline(&mut self.settings_custom_hex_input)
                                                .text_color(palette.text_secondary)
                                                .hint_text(RichText::new("#3584e4").color(palette.text_muted))
                                                .margin(egui::vec2(6.0, 4.0)).min_size(egui::vec2(0.0, 26.0))
                                                .desired_width(85.0)
                                                .font(egui::TextStyle::Monospace);
                                            ui.add(te);

                                            let btn_apply_hex = egui::Button::new(RichText::new("Apply").size(10.5).strong().color(palette.accent_text))
                                                .fill(palette.accent)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(55.0, 22.0));
                                            if ui.add(btn_apply_hex).clicked() {
                                                if let Some(_) = crate::theme::parse_hex_color(&self.settings_custom_hex_input) {
                                                    let formatted = self.settings_custom_hex_input.trim().to_string();
                                                    change_accent = Some(Some(formatted));
                                                }
                                            }

                                            let btn_reset = egui::Button::new(RichText::new("Reset to Theme Default").size(10.5).color(palette.text_muted))
                                                .fill(palette.bg_button)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(140.0, 22.0));
                                            if ui.add(btn_reset).hover_tip("Clear custom accent and restore the native theme palette").clicked() {
                                                change_accent = Some(None);
                                            }
                                        });

                                        ui.add_space(10.0);

                                        // Live Component Preview Box
                                        Frame::none()
                                            .fill(palette.bg_input)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(8.0))
                                            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                                            .show(ui, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(RichText::new("LIVE PREVIEW:").size(9.5).monospace().strong().color(palette.text_muted));
                                                    ui.add_space(6.0);

                                                    // Chip
                                                    Frame::none()
                                                        .fill(palette.accent_subtle)
                                                        .stroke(Stroke::NONE)
                                                        .rounding(Rounding::same(999.0))
                                                        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                                                        .show(ui, |ui| {
                                                            ui.label(RichText::new("● 8080 Active").size(10.0).strong().color(palette.accent));
                                                        });

                                                    ui.add_space(4.0);

                                                    // Button
                                                    let btn_demo = egui::Button::new(RichText::new("Action Button").size(10.5).strong().color(palette.accent_text))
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
                            SettingsTab::Autostart => {
                                // AUTOSTART CARD
                                settings_card(ui, palette,
                                    |ui| {
                                        let is_boot = crate::autostart::is_app_autostart_enabled();

                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(format!("{} Start at login", crate::lucide::ROCKET)).size(13.0).strong().color(palette.text_primary));
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                let mut boot_toggle = is_boot;
                                                if render_modern_toggle_switch(ui, &mut boot_toggle, palette, "Start at login") {
                                                    toggle_boot = true;
                                                }
                                            });
                                        });

                                        ui.add_space(4.0);
                                        ui.label(RichText::new("Open Server Launcher automatically when you sign in.").size(11.0).color(palette.text_muted));
                                        ui.add_space(12.0);

                                        let (status_txt, status_bg, status_fg) = if is_boot {
                                            (format!("{} Startup launch enabled", crate::lucide::CHECK), palette.success_subtle, palette.success)
                                        } else {
                                            (format!("{} Startup launch disabled", crate::lucide::CIRCLE), palette.bg_subtle, palette.text_muted)
                                        };

                                        Frame::none()
                                            .fill(status_bg)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(8.0))
                                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(status_txt).size(11.0).strong().color(status_fg));
                                            });
                                    });
                                let previous = (self.ssh_idle, self.ssh_probe_timeouts);
                                settings_card(ui, palette,
                                    |ui| {
                                        use crate::config::SshIdleMode;
                                        ui.label(RichText::new("SSH command timeout").size(13.0).strong().color(palette.text_primary));
                                        ui.label(RichText::new("Applies to commands launched from the SSH Servers page.").size(10.5).color(palette.text_muted));
                                        let modes = [
                                            (SshIdleMode::PageOrWindowInactive, "When the SSH page or window is inactive"),
                                            (SshIdleMode::WindowInactive, "When the window is inactive"),
                                            (SshIdleMode::Never, "Keep connections open"),
                                        ];
                                        let selected = modes.iter().find(|(mode, _)| *mode == self.ssh_idle.mode).unwrap().1;
                                        egui::ComboBox::from_id_salt("ssh_idle_mode")
                                            .selected_text(selected).show_ui(ui, |ui| {
                                                for (mode, label) in modes {
                                                    ui.selectable_value(&mut self.ssh_idle.mode, mode, label);
                                                }
                                            });
                                        ui.add_enabled(
                                            self.ssh_idle.mode != SshIdleMode::Never,
                                            egui::DragValue::new(&mut self.ssh_idle.minutes).range(1..=120).suffix(" min"),
                                        ).hover_tip("Continuous time inactive before closing the local SSH connection");
                                        ui.add_space(5.0);
                                        ui.label(RichText::new("SSH probe timeouts").size(13.0).strong().color(palette.text_primary));
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("Connection test");
                                            ui.add(egui::DragValue::new(&mut self.ssh_probe_timeouts.connection_test_seconds)
                                                .range(5..=120).suffix(" s"));
                                            ui.label("Port scan");
                                            ui.add(egui::DragValue::new(&mut self.ssh_probe_timeouts.port_scan_seconds)
                                                .range(5..=120).suffix(" s"));
                                        });
                                        ui.label(RichText::new("Applies the next time a test or scan starts.").size(10.5).color(palette.text_muted));
                                    });
                                if previous != (self.ssh_idle, self.ssh_probe_timeouts) {
                                    self.persist_config();
                                }
                            }
                            SettingsTab::Security => {
                                settings_card(ui, palette, |ui| {
                                    ui.label(RichText::new("Active configuration").size(13.0).strong().color(palette.text_primary));
                                    ui.label("The active configuration is not encrypted by the backup feature. A startup lock is not available.");
                                    if ui.button("Open encrypted backups").clicked() {
                                        self.settings_active_tab = SettingsTab::Backup;
                                    }
                                });
                            }
                            SettingsTab::Backup => {
                                self.render_encrypted_backup(ui, palette);
                                // SERVERS IMPORT / EXPORT CARD
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new(format!("{} Configuration Data & Backups", crate::lucide::PACKAGE)).size(13.0).strong().color(palette.text_primary));
                                        ui.add_space(4.0);
                                        ui.label(RichText::new("Legacy JSON. This format is readable and may contain sensitive values in commands or environment variables. Prefer an encrypted backup when sharing or archiving.").size(11.0).color(palette.text_muted));
                                        ui.add_space(14.0);

                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 10.0;

                                            let btn_import = egui::Button::new(RichText::new(format!("{} Import legacy JSON", crate::lucide::DOWNLOAD)).size(11.5).strong().color(palette.accent_text))
                                                .fill(palette.accent)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(160.0, 32.0));
                                            if ui.add(btn_import).hover_tip("Select and import a backup or servers.json file").clicked() {
                                                do_import = true;
                                            }

                                            let btn_export = egui::Button::new(RichText::new(format!("{} Export legacy JSON", crate::lucide::UPLOAD)).size(11.5).strong().color(palette.text_primary))
                                                .fill(palette.bg_button)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(160.0, 32.0));
                                            if ui.add(btn_export).hover_tip("Export all servers, SSH hosts, ADB devices, scripts, commands, and settings").clicked() {
                                                do_export = true;
                                            }
                                        });

                                        if let Some((ref msg, is_err, _)) = self.import_status_msg {
                                            ui.add_space(10.0);
                                            let color = if is_err { palette.danger } else { palette.success };
                                            Frame::none()
                                                .fill(palette.bg_subtle)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(6.0))
                                                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                                .show(ui, |ui| {
                                                    ui.label(RichText::new(msg).size(11.0).color(color));
                                                });
                                        }
                                    });
                            }
                            SettingsTab::Shortcuts => {
                                // KEYBOARD SHORTCUTS MATRIX
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new(format!("{} Keyboard shortcuts", crate::lucide::KEYBOARD)).size(13.0).strong().color(palette.text_primary));
                                        ui.add_space(4.0);
                                        ui.label(RichText::new("Shortcuts for navigation and server controls.").size(11.0).color(palette.text_muted));
                                        ui.add_space(12.0);

                                        let shortcuts = [
                                            ("Ctrl+P / Ctrl+K", "Quick Launch & Command Palette"),
                                            ("Ctrl+,", "Open Settings & Preferences"),
                                            ("Ctrl+A", "Start All Servers"),
                                            ("Ctrl+X", "Stop All Servers"),
                                            ("Ctrl+F", "Focus Instance Search Bar"),
                                            ("Esc", "Close Modals / Dismiss Dialogs"),
                                        ];

                                        for (keys, desc) in shortcuts {
                                            ui.horizontal_top(|ui| {
                                                Frame::none()
                                                    .fill(palette.bg_input)
                                                    .stroke(Stroke::NONE)
                                                    .rounding(Rounding::same(6.0))
                                                    .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                                                    .show(ui, |ui| {
                                                        ui.set_width(110.0);
                                                        ui.label(RichText::new(keys).size(10.5).monospace().strong().color(palette.accent));
                                                    });
                                                ui.add_space(6.0);
                                                ui.add(egui::Label::new(RichText::new(desc).size(11.5).color(palette.text_secondary)).wrap());
                                            });
                                            ui.add_space(3.0);
                                        }
                                    });
                            }
                            SettingsTab::RemoteDesktop => {
                                let previous = self.remote_desktop_settings.clone();
                                let saved_pins = crate::remote_desktop::trust::saved_pins(
                                    &self.config_path,
                                    &self.ssh_hosts,
                                );
                                let mut remove_pin = None;
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new(format!("{} Remote desktop viewer", SettingsTab::RemoteDesktop.icon())).size(13.0).strong().color(palette.text_primary));
                                        ui.add_space(4.0);
                                        ui.checkbox(&mut self.remote_desktop_settings.show_live_fps, "Show remote update rates by default");
                                        ui.label(RichText::new("Shows received update batches and texture uploads per second in viewer windows.").size(10.5).color(palette.text_muted));
                                        setting_row(ui, palette, "Share images by default over RDP",
                                            "Applies when clipboard sync is enabled. Per-session overrides still apply; SSH clipboard bridges stay opt-in.",
                                            |ui, label| { ui.checkbox(&mut self.remote_desktop_settings.clipboard_images, label); });
                                        ui.checkbox(&mut self.remote_desktop_settings.host_key_enabled, "Use Right Ctrl host key (Linux/X11)");
                                        ui.label(RichText::new("Right Ctrl + F fullscreen, + S screenshot, + R recording, + D disconnect, + K send keys.").size(10.5).color(palette.text_muted));
                                        #[cfg(windows)]
                                        if WINDOWS_EDITION {
                                            ui.checkbox(&mut self.remote_desktop_settings.send_windows_system_keys, "Send Windows system keys to remote session");
                                            let key = &mut self.remote_desktop_settings.windows_capture_release_function_key;
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label("Release capture with Ctrl+Alt+Shift");
                                                egui::ComboBox::from_id_salt("windows_capture_release")
                                                    .selected_text(format!("F{}", (*key).clamp(10, 12)))
                                                    .show_ui(ui, |ui| {
                                                        for function in 10..=12 {
                                                            ui.selectable_value(key, function, format!("F{function}"));
                                                        }
                                                    });
                                            });
                                        }
                                    });
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new("New connection profiles").size(13.0).strong().color(palette.text_primary));
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("New RDP/VNC profile quality");
                                            egui::ComboBox::from_id_salt("remote_desktop_default_quality")
                                                .selected_text(match self.remote_desktop_settings.default_quality {
                                                    crate::remote_desktop::profile::Quality::Auto => "Auto",
                                                    crate::remote_desktop::profile::Quality::Best => "Best",
                                                    crate::remote_desktop::profile::Quality::Good => "Good",
                                                    crate::remote_desktop::profile::Quality::Fast => "Fast",
                                                })
                                                .show_ui(ui, |ui| {
                                                    for (quality, label) in [
                                                        (crate::remote_desktop::profile::Quality::Auto, "Auto"),
                                                        (crate::remote_desktop::profile::Quality::Best, "Best"),
                                                        (crate::remote_desktop::profile::Quality::Good, "Good"),
                                                        (crate::remote_desktop::profile::Quality::Fast, "Fast"),
                                                    ] {
                                                        ui.selectable_value(
                                                            &mut self.remote_desktop_settings.default_quality,
                                                            quality,
                                                            label,
                                                        );
                                                    }
                                                });
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("New RDP/VNC profile clipboard");
                                            egui::ComboBox::from_id_salt("remote_desktop_default_clipboard")
                                                .selected_text(match self.remote_desktop_settings.default_clipboard {
                                                    crate::remote_desktop::profile::Clipboard::Both => "Both directions",
                                                    crate::remote_desktop::profile::Clipboard::RemoteToLocal => "Remote to local",
                                                    crate::remote_desktop::profile::Clipboard::LocalToRemote => "Local to remote",
                                                    crate::remote_desktop::profile::Clipboard::Off => "Off",
                                                })
                                                .show_ui(ui, |ui| {
                                                    for (direction, label) in [
                                                        (crate::remote_desktop::profile::Clipboard::Both, "Both directions"),
                                                        (crate::remote_desktop::profile::Clipboard::RemoteToLocal, "Remote to local"),
                                                        (crate::remote_desktop::profile::Clipboard::LocalToRemote, "Local to remote"),
                                                        (crate::remote_desktop::profile::Clipboard::Off, "Off"),
                                                    ] {
                                                        ui.selectable_value(
                                                            &mut self.remote_desktop_settings.default_clipboard,
                                                            direction,
                                                            label,
                                                        );
                                                    }
                                                });
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("Clipboard image size limit");
                                            ui.add(egui::Slider::new(
                                                &mut self.remote_desktop_settings.clipboard_image_limit_mb,
                                                1..=64,
                                            ).suffix(" MB"));
                                        });
                                        ui.label(RichText::new("Limits images sent or received through RDP clipboard sharing.").size(10.5).color(palette.text_muted));
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("New viewer scaling");
                                            egui::ComboBox::from_id_salt("remote_desktop_default_scaling")
                                                .selected_text(match self.remote_desktop_settings.default_scaling {
                                                    crate::remote_desktop::profile::Scaling::Fit => "Fit",
                                                    crate::remote_desktop::profile::Scaling::Native => "100%",
                                                    crate::remote_desktop::profile::Scaling::Fill => "Fill",
                                                })
                                                .show_ui(ui, |ui| {
                                                    for (scaling, label) in [
                                                        (crate::remote_desktop::profile::Scaling::Fit, "Fit"),
                                                        (crate::remote_desktop::profile::Scaling::Native, "100%"),
                                                        (crate::remote_desktop::profile::Scaling::Fill, "Fill"),
                                                    ] {
                                                        ui.selectable_value(
                                                            &mut self.remote_desktop_settings.default_scaling,
                                                            scaling,
                                                            label,
                                                        );
                                                    }
                                                });
                                        });
                                        ui.checkbox(
                                            &mut self.remote_desktop_settings.default_auto_reconnect,
                                            "Auto-reconnect new RDP/VNC profiles",
                                        );
                                        ui.label(RichText::new("These apply only when creating new host protocol profiles.").size(10.5).color(palette.text_muted));
                                    });
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new("Decoding and capture").size(13.0).strong().color(palette.text_primary));
                                        ui.label(RichText::new("RDP H.264 decoder").size(12.0).strong().color(palette.text_primary));
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.button("Choose Cisco OpenH264 library…").clicked() {
                                                if let Some(path) = rfd::FileDialog::new().pick_file() {
                                                    self.remote_desktop_settings.h264_library_path = Some(path);
                                                }
                                            }
                                            if self.remote_desktop_settings.h264_library_path.is_some()
                                                && ui.button("Clear").clicked()
                                            {
                                                self.remote_desktop_settings.h264_library_path = None;
                                            }
                                        });
                                        ui.label(
                                            RichText::new(self.remote_desktop_settings.h264_library_path.as_ref()
                                                .map_or_else(|| "Not configured; RDP uses its other supported codecs.".to_owned(), |path| path.display().to_string()))
                                                .size(10.5).monospace().color(palette.text_muted),
                                        );
                                        ui.label(RichText::new("Select an official Cisco OpenH264 library. The loader checks supported release hashes; the app does not bundle the decoder.").size(10.5).color(palette.text_muted));
                                        ui.checkbox(
                                            &mut self.remote_desktop_settings.copy_screenshots_to_clipboard,
                                            "Copy screenshots to the clipboard by default",
                                        );
                                        ui.add_space(8.0);
                                        ui.checkbox(&mut self.remote_desktop_settings.warn_unencrypted_vnc, "Warn before direct VNC connections to public or unknown hosts");
                                        ui.label(RichText::new("Direct classic VNC does not encrypt screen updates or input. The warning offers an SSH tunnel before connecting.").size(10.5).color(palette.text_muted));
                                        ui.add_space(8.0);
                                        ui.label(RichText::new("Screenshot folder").size(12.0).strong().color(palette.text_primary));
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.button("Choose folder…").clicked() {
                                                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                                    self.remote_desktop_settings.screenshot_folder = Some(path);
                                                }
                                            }
                                            if self.remote_desktop_settings.screenshot_folder.is_some()
                                                && ui.button("Use default").clicked()
                                            {
                                                self.remote_desktop_settings.screenshot_folder = None;
                                            }
                                        });
                                        ui.label(
                                            RichText::new(self.remote_desktop_settings.screenshot_folder.as_ref()
                                                .map_or_else(|| "Default: Pictures/ServerLauncher".to_owned(), |path| path.display().to_string()))
                                                .size(10.5).monospace().color(palette.text_muted),
                                        );
                                        ui.add_space(8.0);
                                        ui.label(RichText::new("Recording folder").size(12.0).strong().color(palette.text_primary));
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.button("Choose folder…").clicked() {
                                                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                                    self.remote_desktop_settings.recording_folder = Some(path);
                                                }
                                            }
                                            if self.remote_desktop_settings.recording_folder.is_some()
                                                && ui.button("Use default").clicked()
                                            {
                                                self.remote_desktop_settings.recording_folder = None;
                                            }
                                        });
                                        ui.label(
                                            RichText::new(self.remote_desktop_settings.recording_folder.as_ref()
                                                .map_or_else(|| "Default: Pictures/ServerLauncher".to_owned(), |path| path.display().to_string()))
                                                .size(10.5).monospace().color(palette.text_muted),
                                        );
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Recording frame rate").size(12.0).strong().color(palette.text_primary));
                                            egui::ComboBox::from_id_salt("remote_recording_fps")
                                                .selected_text(format!("{} FPS", self.remote_desktop_settings.recording_fps))
                                                .show_ui(ui, |ui| {
                                                    for fps in [15, 24, 30, 60] {
                                                        ui.selectable_value(
                                                            &mut self.remote_desktop_settings.recording_fps,
                                                            fps,
                                                            format!("{fps} FPS"),
                                                        );
                                                    }
                                                });
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Recording format").size(12.0).strong().color(palette.text_primary));
                                            egui::ComboBox::from_id_salt("remote_recording_format")
                                                .selected_text(match self.remote_desktop_settings.recording_format {
                                                    crate::config::RemoteRecordingFormat::Mp4 => "MP4 (H.264)",
                                                    crate::config::RemoteRecordingFormat::Webm => "WebM (VP9)",
                                                    crate::config::RemoteRecordingFormat::PngSequence => "PNG sequence",
                                                })
                                                .show_ui(ui, |ui| {
                                                    ui.selectable_value(
                                                        &mut self.remote_desktop_settings.recording_format,
                                                        crate::config::RemoteRecordingFormat::Mp4,
                                                        "MP4 (H.264)",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.remote_desktop_settings.recording_format,
                                                        crate::config::RemoteRecordingFormat::Webm,
                                                        "WebM (VP9)",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.remote_desktop_settings.recording_format,
                                                        crate::config::RemoteRecordingFormat::PngSequence,
                                                        "PNG sequence",
                                                    );
                                                });
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.button("Choose FFmpeg executable…").clicked() {
                                                if let Some(path) =
                                                    rfd::FileDialog::new().pick_file()
                                                {
                                                    self.remote_desktop_settings.ffmpeg_path = Some(path);
                                                }
                                            }
                                            if self.remote_desktop_settings.ffmpeg_path.is_some()
                                                && ui.button("Use PATH").clicked()
                                            {
                                                self.remote_desktop_settings.ffmpeg_path = None;
                                            }
                                        });
                                        ui.label(
                                            RichText::new(
                                                self.remote_desktop_settings
                                                    .ffmpeg_path
                                                    .as_ref()
                                                    .map_or_else(
                                                        || "Default: ffmpeg from PATH".to_owned(),
                                                        |path| path.display().to_string(),
                                                    ),
                                            )
                                            .size(10.5)
                                            .monospace()
                                            .color(palette.text_muted),
                                        );
                                    });
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new("Trusted RDP certificates").size(13.0).strong().color(palette.text_primary));
                                        match &saved_pins {
                                            Ok(pins) if pins.is_empty() => {
                                                ui.label(RichText::new("No saved certificate fingerprints.").size(10.5).color(palette.text_muted));
                                            }
                                            Ok(pins) => {
                                                for (index, pin) in pins.iter().enumerate() {
                                                    Frame::none()
                                                        .fill(palette.bg_card)
                                                        .rounding(Rounding::same(8.0))
                                                        .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                                                        .show(ui, |ui| {
                                                            ui.horizontal_wrapped(|ui| {
                                                                ui.vertical(|ui| {
                                                                    ui.label(RichText::new(&pin.name).size(11.5).color(palette.text_primary));
                                                                    ui.add(egui::Label::new(RichText::new(&pin.fingerprint).size(9.5).monospace().color(palette.text_muted)).wrap());
                                                                });
                                                                if ui.button("Remove trust").clicked() {
                                                                    remove_pin = Some(index);
                                                                }
                                                            });
                                                        });
                                                }
                                            }
                                            Err(_) => {
                                                ui.label(RichText::new("Could not read saved certificate fingerprints.").size(10.5).color(palette.danger));
                                            }
                                        }
                                    });
                                if let (Some(index), Ok(pins)) = (remove_pin, saved_pins) {
                                    if let Some(pin) = pins.get(index) {
                                        if crate::remote_desktop::trust::remove_saved_pin(&pin.path).is_err() {
                                            self.import_status_msg = Some(("Could not remove the saved RDP certificate fingerprint.".into(), true, std::time::Instant::now()));
                                        }
                                    }
                                }
                                if previous != self.remote_desktop_settings {
                                    self.persist_config();
                                }
                            }
                            SettingsTab::Logs => {
                                let previous = self.log_settings.clone();
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new(format!("{} Log storage", SettingsTab::Logs.icon()))
                                            .size(13.0).strong().color(palette.text_primary));
                                        ui.checkbox(&mut self.log_settings.save_to_file, "Save logs to file");
                                        if !self.log_settings.save_to_file {
                                            ui.label(RichText::new("New logs are kept until the app closes.").color(palette.text_muted));
                                        }
                                        ui.add_enabled_ui(self.log_settings.save_to_file, |ui| {
                                            egui::Grid::new("settings_log_limits")
                                                .spacing([14.0, 5.0])
                                                .show(ui, |ui| {
                                                    ui.label("Max file size");
                                                    ui.add(egui::DragValue::new(&mut self.log_settings.max_file_mb)
                                                        .range(1..=100).suffix(" MB"));
                                                    ui.end_row();

                                                    ui.label("Files to keep");
                                                    ui.add(egui::DragValue::new(&mut self.log_settings.files_to_keep)
                                                        .range(1..=20));
                                                    ui.end_row();

                                                    ui.label("Minimum level to save");
                                                    egui::ComboBox::from_id_salt("logs_min_level")
                                                        .selected_text(self.log_settings.min_level.label())
                                                        .show_ui(ui, |ui| {
                                                            for level in crate::launcher_logs::Level::ALL {
                                                                ui.selectable_value(&mut self.log_settings.min_level, level, level.label());
                                                            }
                                                        });
                                                    ui.end_row();
                                                });
                                            crate::launcher_logs_view::persistence_filters(ui, &mut self.log_settings);
                                        });
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            if ui.button("Open logs folder").clicked() {
                                                if let Some(folder) = crate::launcher_logs::folder() {
                                                    std::thread::spawn(move || {
                                                        #[cfg(windows)]
                                                        let program = "explorer.exe";
                                                        #[cfg(target_os = "macos")]
                                                        let program = "open";
                                                        #[cfg(not(any(windows, target_os = "macos")))]
                                                        let program = "xdg-open";
                                                        let result = std::fs::create_dir_all(&folder).and_then(|_| {
                                                            std::process::Command::new(program).arg(folder).spawn()
                                                        });
                                                        if let Err(error) = result {
                                                            crate::launcher_logs::record(
                                                                crate::launcher_logs::Level::Warn,
                                                                crate::launcher_logs::Source::System,
                                                                None,
                                                                format!("Could not open logs folder: {error}"),
                                                            );
                                                        }
                                                    });
                                                }
                                            }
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
                                        });
                                        if let Some(warning) = crate::launcher_logs::warning() {
                                            ui.label(RichText::new(warning).color(palette.warning));
                                        }
                                    });
                                if previous != self.log_settings {
                                    crate::launcher_logs::configure(self.log_settings.clone());
                                    self.persist_config();
                                }
                            }
                            SettingsTab::About => {
                                crate::updater::render(ui, palette);
                                // DIAGNOSTICS & SYSTEM INFO
                                settings_card(ui, palette,
                                    |ui| {
                                        ui.label(RichText::new(format!("{} System Diagnostics", crate::lucide::INFO)).size(13.0).strong().color(palette.text_primary));
                                        ui.add_space(10.0);

                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Host LAN IP:").size(11.0).color(palette.text_muted));
                                            ui.label(RichText::new(&self.lan_ip).size(11.0).monospace().strong().color(palette.text_primary));
                                            ui.add_space(12.0);
                                            ui.label(RichText::new("Managed Servers:").size(11.0).color(palette.text_muted));
                                            ui.label(RichText::new(format!("{}", self.services.len())).size(11.0).strong().color(palette.text_primary));
                                        });

                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Active Config File:").size(11.0).color(palette.text_muted));
                                            ui.add(egui::Label::new(RichText::new(self.config_path.display().to_string()).size(10.5).monospace().color(palette.text_secondary)).truncate()).hover_tip(self.config_path.display().to_string());
                                        });
                                    });
                            }
                        }
                    });
                });

                ui.add_space(3.0);

                // Footer Done Button
                ui.horizontal(|ui| {
                    ui.set_min_height(30.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_done = egui::Button::new(RichText::new("Done").size(12.0).strong().color(palette.accent_text))
                            .fill(palette.accent)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(999.0))
                            .min_size(egui::vec2(90.0, 30.0));
                        if ui.add(btn_done).clicked() {
                            close_requested = true;
                        }
                    });
                });
            });

        if close_requested {
            is_open = false;
        }

        // Apply any actions after UI pass (avoids borrow conflict)
        if let Some(acc) = change_accent {
            self.custom_accent_color = acc;
            let pal = self.palette();
            ctx.set_visuals(pal.egui_visuals());
            self.last_applied_palette = Some(pal);
            self.persist_config();
        }
        if let Some(thm) = change_theme {
            if thm != self.theme {
                self.theme = thm;
                let pal = self.palette();
                ctx.set_visuals(pal.egui_visuals());
                self.last_applied_palette = Some(pal);
                self.persist_config();
            }
        }
        if toggle_boot {
            let is_boot = crate::autostart::is_app_autostart_enabled();
            let new_state = !is_boot;
            let _ = crate::autostart::set_app_autostart(new_state);
            self.app_autostart = new_state;
            self.persist_config();
        }
        if do_import {
            self.import_servers_from_file_dialog();
            let pal = self.palette();
            ctx.set_visuals(pal.egui_visuals());
            self.last_applied_palette = Some(pal);
        }
        if do_export {
            self.export_servers_to_file_dialog();
        }

        if !is_open || self.settings_active_tab != SettingsTab::Backup {
            self.backup_ui = BackupUiState::default();
        }
        self.settings_modal_open = is_open;
    }
}
