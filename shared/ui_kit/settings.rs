use super::*;
use crate::remote_desktop::ui_kit as kit;

include!("backup.rs");
include!("settings/sudo_popup.rs");
include!("settings/delete_logs_popup.rs");
include!("settings/panel_layout.rs");
include!("settings/appearance.rs");
include!("settings/startup.rs");
include!("settings/security.rs");
include!("settings/data_backup.rs");
include!("settings/shortcuts.rs");
include!("settings/remote_desktop.rs");
include!("settings/logs.rs");
include!("settings/about.rs");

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


// These changes must wait until the window has finished drawing.
#[derive(Default)]
struct SettingsActions {
    change_theme: Option<ThemeMode>,
    change_accent: Option<Option<String>>,
    toggle_boot: bool,
    do_import: bool,
    do_export: bool,
}

impl LauncherApp {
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

        let mut actions = SettingsActions::default();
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
                                SettingsTab::Appearance => self.settings_appearance(ui, palette, &mut actions),
                                SettingsTab::Autostart => self.settings_startup(ui, palette, &mut actions),
                                SettingsTab::Security => self.settings_security(ui, palette, &mut actions),
                                SettingsTab::Backup => self.settings_data_backup(ui, palette, &mut actions),
                                SettingsTab::Shortcuts => settings_shortcuts(ui, palette),
                                SettingsTab::RemoteDesktop => self.settings_remote_desktop(ui, palette),
                                SettingsTab::Logs => self.settings_logs(ui, palette),
                                SettingsTab::About => self.settings_about(ui, palette),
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
        if let Some(acc) = actions.change_accent {
            self.custom_accent_color = acc;
            let pal = self.palette();
            ctx.set_visuals(pal.egui_visuals());
            self.last_applied_palette = Some(pal);
            self.persist_config();
        }
        if let Some(thm) = actions.change_theme {
            if thm != self.theme {
                self.theme = thm;
                let pal = self.palette();
                ctx.set_visuals(pal.egui_visuals());
                self.last_applied_palette = Some(pal);
                self.persist_config();
            }
        }
        if actions.toggle_boot && self.legacy_settings_action_allowed() {
            let is_boot = crate::autostart::is_app_autostart_enabled();
            let new_state = !is_boot;
            let _ = crate::autostart::set_app_autostart(new_state);
            self.app_autostart = new_state;
            self.persist_config();
        }
        if actions.do_import && self.legacy_settings_action_allowed() {
            self.import_servers_from_file_dialog();
            let pal = self.palette();
            ctx.set_visuals(pal.egui_visuals());
            self.last_applied_palette = Some(pal);
        }
        if actions.do_export {
            self.export_servers_to_file_dialog();
        }

        if !is_open || self.settings_active_tab != SettingsTab::Backup {
            self.backup_ui = BackupUiState::default();
        }
        self.settings_modal_open = is_open;
    }
}
