use super::*;

mod processes;
mod overview;
mod cpu;
mod ram;
mod gpu;
mod storage;
mod wifi;
mod data_usage;
mod power;
mod bluetooth;
mod temperature;

const WINDOWS_EDITION: bool = false;
include!("../../../shared/app/sensors/navigation.rs");
include!("../../../shared/app/sensors/dashboard.rs");

fn platform_hardware_access(_app: &mut LauncherApp, _ui: &mut Ui, _host_id: Option<&str>) {}

impl LauncherApp {
    fn refresh_local_sensors_if_due(&mut self, ui: &Ui) {
        if self.sensors_refresh_interval > 0 && self.last_sensors_refresh.elapsed() >= Duration::from_secs(self.sensors_refresh_interval as u64) {
            let include_top = (self.sensors_subtab == SensorsSubTab::TopApps && self.sensors_top_apps_visited)
                || self.sensors_subtab == SensorsSubTab::Ram;
            self.trigger_local_sensors_query(include_top, Some(ui.ctx().clone()));
            self.last_sensors_refresh = Instant::now();
        }
    }

    pub(in crate::app) fn render_sensor_permission(&mut self, ctx: &Context, palette: &crate::theme::ThemePalette) {
        if !cfg!(target_os = "linux") {
            return;
        }
        if self.sensors_refresh_after_grant && !self.sensors_in_flight.load(std::sync::atomic::Ordering::SeqCst) {
            self.sensors_refresh_after_grant = false;
            let include_processes = matches!(self.sensors_subtab, SensorsSubTab::TopApps | SensorsSubTab::Ram);
            self.trigger_local_sensors_query(include_processes, Some(ctx.clone()));
        }
        if self.selected_machine != "local" || self.active_sidebar_tab != SidebarTab::Sensors {
            self.sensors_permission_answered = false;
            self.sensors_permission_error = None;
            return;
        }
        let snapshot = &self.sensors_snapshot;
        let needs_protected_readings = !snapshot.hardware_access_unlocked
            && (snapshot.cpu_power_watts.is_none() || snapshot.memory_hw.is_none()
                || snapshot.gpus.iter().any(|gpu| matches!(gpu.driver.as_str(), "i915" | "xe") && gpu.engine_loads.is_empty()));
        if self.sensors_permission_answered || !needs_protected_readings || self.sudo_popup.open || self.settings_modal_open {
            return;
        }
        let action = PendingSudoAction::UnlockSensorAccess;
        if self.systemd_actions_in_flight.lock().unwrap().contains(&action.key(None)) {
            return;
        }

        let dialog_id = egui::Id::new("sensor_permission");
        crate::modals::modal_backdrop(ctx, dialog_id);
        let mut grant = false;
        let mut dismiss = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape));
        let width = (ctx.screen_rect().width() - 56.0).clamp(210.0, 310.0);
        egui::Window::new("Sensor permissions")
            .id(dialog_id)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .default_size(egui::vec2(width, 0.0))
            .max_width(width)
            .frame(
                Frame::none()
                    .fill(palette.bg_card)
                    .rounding(Rounding::same(14.0))
                    .inner_margin(egui::Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                use crate::remote_desktop::ui_kit as kit;
                kit::apply_text_styles(ui);
                ui.set_width(width);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
                ui.horizontal(|ui| {
                    Frame::none()
                        .fill(palette.accent_subtle)
                        .rounding(Rounding::same(7.0))
                        .inner_margin(egui::Margin::same(5.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(crate::lucide::SHIELD).size(12.0).color(palette.accent));
                        });
                    ui.label(RichText::new("Sensor permissions").size(14.0).strong().color(palette.text_primary));
                });
                ui.label(RichText::new("Some hardware readings need sudo permissions. Allow Server Launcher to read them?")
                    .color(palette.text_secondary));
                if let Some(error) = &self.sensors_permission_error {
                    ScrollArea::vertical()
                        .id_salt("sensor_permission_error")
                        .max_height(72.0)
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(error).color(palette.danger)).wrap());
                        });
                }
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let button = ui.add(
                            egui::Button::new(RichText::new("Grant sudo").color(palette.accent_text))
                                .fill(palette.accent)
                                .stroke(Stroke::NONE)
                                .rounding(Rounding::same(9.0))
                                .min_size(egui::vec2(84.0, 29.0)),
                        );
                        kit::focus_ring(ui, palette, &button, button.rect, 9.0);
                        grant = button.clicked();
                        let button = kit::secondary_button(ui, "Don’t grant", palette);
                        kit::focus_ring(ui, palette, &button, button.rect, 9.0);
                        dismiss |= button.clicked();
                    });
                });
            });
        if grant || dismiss {
            self.sensors_permission_answered = true;
            self.sensors_permission_error = None;
            if grant && !dismiss {
                self.queue_systemd_action(action, None, None);
            }
        }
    }
}
