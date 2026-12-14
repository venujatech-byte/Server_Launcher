use egui::{pos2, Align, Align2, Layout, Rect, Vec2};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdbScreenMirrorMode {
    #[default]
    BuiltIn,
    Scrcpy,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdbSubTab {
    #[default]
    Overview,
    ScreenShare,
    Messages,
    Calls,
    Photos,
    Notifications,
    Storage,
    Apps,
    Clipboard,
    Terminal,
    Wireless,
    Firmware,
}

#[allow(dead_code)]
impl AdbSubTab {
    pub fn all() -> &'static [AdbSubTab] {
        &[
            AdbSubTab::Overview,
            AdbSubTab::ScreenShare,
            AdbSubTab::Messages,
            AdbSubTab::Calls,
            AdbSubTab::Photos,
            AdbSubTab::Notifications,
            AdbSubTab::Storage,
            AdbSubTab::Apps,
            AdbSubTab::Clipboard,
            AdbSubTab::Terminal,
            AdbSubTab::Wireless,
            AdbSubTab::Firmware,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            AdbSubTab::Overview => "Overview",
            AdbSubTab::ScreenShare => "Screen Share",
            AdbSubTab::Messages => "Messages",
            AdbSubTab::Calls => "Calls",
            AdbSubTab::Photos => "Photos",
            AdbSubTab::Notifications => "Notifications",
            AdbSubTab::Storage => "Storage",
            AdbSubTab::Apps => "Apps",
            AdbSubTab::Clipboard => "Clipboard",
            AdbSubTab::Terminal => "Terminal",
            AdbSubTab::Wireless => "Wireless",
            AdbSubTab::Firmware => "Firmware",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            AdbSubTab::Overview => crate::lucide::SMARTPHONE,
            AdbSubTab::ScreenShare => crate::lucide::SCREEN_SHARE,
            AdbSubTab::Messages => crate::lucide::MESSAGE_SQUARE,
            AdbSubTab::Calls => crate::lucide::PHONE,
            AdbSubTab::Photos => crate::lucide::IMAGE,
            AdbSubTab::Notifications => crate::lucide::BELL,
            AdbSubTab::Storage => crate::lucide::STORAGE,
            AdbSubTab::Apps => crate::lucide::LAYOUT_GRID,
            AdbSubTab::Clipboard => crate::lucide::CLIPBOARD,
            AdbSubTab::Terminal => crate::lucide::TERMINAL,
            AdbSubTab::Wireless => crate::lucide::WIFI,
            AdbSubTab::Firmware => crate::lucide::ZAP,
        }
    }
}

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

    // ═════════════════════════════════════════════════════════════════════════
    // ADD / CONNECT ADB DEVICE MODAL
    // ═════════════════════════════════════════════════════════════════════════
    fn start_adb_setup(&mut self, ctx: &egui::Context) {
        if self.adb_setup_result.is_some() {
            return;
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        self.adb_setup_result = Some(receiver);
        self.adb_status_msg = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(crate::adb::setup_platform_tools());
            ctx.request_repaint();
        });
    }

    pub fn render_adb_add_modal(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.adb_setup_result.as_ref().and_then(|receiver| match receiver.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err("Android setup ended unexpectedly.".into())),
        }) {
            self.adb_setup_result = None;
            match result {
                Ok(devices) => self.adb_detected_devices = devices,
                Err(error) => {
                    self.adb_detected_devices.clear();
                    self.adb_status_msg = Some((error, true, Instant::now()));
                }
            }
        }
        if !self.adb_add_modal_open {
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.adb_add_modal_open = false;
            return;
        }

        let p = self.palette();
        let screen = ctx.screen_rect();
        let modal_w = 600.0_f32.min(screen.width() - 32.0);

        // Backdrop overlay
        let dialog_id = egui::Id::new("adb_add_device_dialog");
        let bg_resp = crate::modals::modal_backdrop(ctx, dialog_id);
        if bg_resp.clicked() {
            self.adb_add_modal_open = false;
        }

        egui::Window::new("Connect Android Device (ADB)")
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
                    .inner_margin(egui::Margin::symmetric(20.0, 18.0)),
            )
            .show(ctx, |ui| {
                // Header
                ui.horizontal(|ui| {
                    Frame::none()
                        .fill(Color32::from_rgb(14, 40, 58))
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(crate::lucide::SMARTPHONE).size(14.0).color(Color32::from_rgb(56, 189, 248)));
                        });
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Connect Android Device (ADB)").size(15.0).strong().color(p.text_primary));
                        ui.label(RichText::new("Pair attached USB devices or connect via Wireless ADB (TCP/IP)").size(11.0).color(p.text_muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn_close = egui::Button::new(RichText::new(crate::lucide::X).size(12.0).color(p.text_muted))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(999.0))
                            .min_size(Vec2::splat(26.0));
                        if ui.add(btn_close).hover_tip("Close dialog (Esc)").clicked() {
                            self.adb_add_modal_open = false;
                        }
                    });
                });

                ui.add_space(12.0);

                // Section 1: Detected Devices on Host
                ui.horizontal(|ui| {
                    ui.label(RichText::new("DETECTED DEVICES ON HOST").size(10.0).monospace().strong().color(p.text_secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn_rescan = egui::Button::new(RichText::new(format!("{} Refresh Devices", crate::lucide::REFRESH_CW)).size(10.5).color(p.text_secondary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_rescan).clicked() {
                            self.start_adb_setup(ctx);
                        }
                    });
                });

                ui.add_space(6.0);

                Frame::none()
                    .fill(Color32::from_rgb(12, 13, 19))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(28, 30, 44)))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if self.adb_setup_result.is_some() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Preparing Android Platform-Tools…");
                            });
                        } else if let Some((error, true, _)) = &self.adb_status_msg {
                            ui.colored_label(p.danger, error);
                        } else if self.adb_detected_devices.is_empty() {
                            ui.vertical_centered(|ui| {
                                ui.add_space(6.0);
                                ui.label(RichText::new(crate::lucide::INFO).size(16.0).color(p.text_muted));
                                ui.add_space(2.0);
                                ui.label(RichText::new("No attached ADB devices found.").size(11.0).color(p.text_secondary));
                                ui.label(RichText::new("Connect your Android device via USB with USB Debugging enabled, or connect wirelessly below.").size(9.5).color(p.text_muted));
                                ui.add_space(6.0);
                            });
                        } else {
                            let mut add_target: Option<crate::adb::AdbDeviceInfo> = None;
                            for dev in &self.adb_detected_devices {
                                ui.horizontal(|ui| {
                                    let is_online = dev.state == "device";
                                    let state_col = if is_online { p.success } else if dev.state == "unauthorized" { p.warning } else { p.danger };

                                    ui.label(RichText::new(crate::lucide::SMARTPHONE).size(15.0).color(state_col));
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&dev.model).size(12.0).strong().color(p.text_primary));
                                            ui.label(RichText::new(format!("• {}", dev.state)).size(9.5).color(state_col));
                                        });
                                        ui.label(RichText::new(format!("Serial: {}", dev.serial)).size(9.5).monospace().color(p.text_muted));
                                    });

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let already_added = self.adb_devices.iter().any(|d| d.serial == dev.serial);
                                        if already_added {
                                            ui.label(RichText::new("Added").size(10.5).color(p.text_muted));
                                        } else {
                                            let btn = egui::Button::new(RichText::new("+ Add Device").size(11.0).strong().color(Color32::WHITE))
                                                .fill(p.accent)
                                                .rounding(Rounding::same(6.0));
                                            if ui.add(btn).clicked() {
                                                add_target = Some(dev.clone());
                                            }
                                        }
                                    });
                                });
                                ui.separator();
                            }

                            if let Some(dev) = add_target {
                                let id = format!("adb_{}", dev.serial.replace(['.', ':', '-'], "_"));
                                let is_wireless = dev.serial.contains(':');
                                let cfg = crate::config::AdbDeviceConfig {
                                    id: id.clone(),
                                    name: dev.model.clone(),
                                    serial: dev.serial.clone(),
                                    is_wireless,
                                    ip_port: if is_wireless { Some(dev.serial.clone()) } else { None },
                                    scrcpy_max_fps: Some(60),
                                    scrcpy_bitrate_mbps: Some(8),
                                    scrcpy_stay_awake: true,
                                    scrcpy_turn_screen_off: false,
                                    scrcpy_no_audio: false,
                                };
                                self.adb_devices.push(cfg);
                                self.persist_config();
                                self.selected_machine = id;
                                self.adb_add_modal_open = false;
                            }
                        }
                    });

                ui.add_space(14.0);

                // Section 2: Connect Wireless ADB Target (IP:Port)
                ui.label(RichText::new("CONNECT WIRELESS ADB (TCP/IP)").size(10.0).monospace().strong().color(p.text_secondary));
                ui.add_space(6.0);

                Frame::none()
                    .fill(Color32::from_rgb(12, 13, 19))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(28, 30, 44)))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Target IP Address:").size(10.5).color(p.text_secondary));
                                ui.add(egui::TextEdit::singleline(&mut self.adb_wireless_ip_input).hint_text("192.168.1.100").desired_width(180.0));
                            });
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Port:").size(10.5).color(p.text_secondary));
                                ui.add(egui::TextEdit::singleline(&mut self.adb_wireless_port_input).hint_text("5555").desired_width(70.0));
                            });
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Device Alias (Optional):").size(10.5).color(p.text_secondary));
                                ui.add(egui::TextEdit::singleline(&mut self.adb_device_name_input).hint_text("e.g. Pixel 7").desired_width(160.0));
                            });
                        });

                        ui.add_space(10.0);

                        let mut connect_now = false;
                        ui.horizontal(|ui| {
                            let btn_conn = egui::Button::new(RichText::new(format!("{} Connect Wireless Target", crate::lucide::WIFI)).size(11.5).strong().color(Color32::WHITE))
                                .fill(Color32::from_rgb(2, 132, 199))
                                .rounding(Rounding::same(6.0))
                                .min_size(Vec2::new(180.0, 28.0));
                            if ui.add(btn_conn).clicked() {
                                connect_now = true;
                            }
                        });

                        if connect_now {
                            let ip = self.adb_wireless_ip_input.trim();
                            let port = self.adb_wireless_port_input.trim();
                            let target = format!("{}:{}", ip, port);
                            match crate::adb::connect_wireless(&target) {
                                Ok(msg) => {
                                    let id = format!("adb_{}", target.replace(['.', ':', '-'], "_"));
                                    let name = if self.adb_device_name_input.trim().is_empty() {
                                        format!("Wireless Android ({})", ip)
                                    } else {
                                        self.adb_device_name_input.trim().to_string()
                                    };
                                    let cfg = crate::config::AdbDeviceConfig {
                                        id: id.clone(),
                                        name,
                                        serial: target.clone(),
                                        is_wireless: true,
                                        ip_port: Some(target),
                                        scrcpy_max_fps: Some(60),
                                        scrcpy_bitrate_mbps: Some(8),
                                        scrcpy_stay_awake: true,
                                        scrcpy_turn_screen_off: false,
                                        scrcpy_no_audio: false,
                                    };
                                    if !self.adb_devices.iter().any(|d| d.serial == cfg.serial) {
                                        self.adb_devices.push(cfg);
                                        self.persist_config();
                                    }
                                    self.selected_machine = id;
                                    self.adb_status_msg = Some((format!("Connected: {}", msg), false, Instant::now()));
                                    self.adb_add_modal_open = false;
                                }
                                Err(err) => {
                                    self.adb_status_msg = Some((format!("Connect failed: {}", err), true, Instant::now()));
                                }
                            }
                        }
                    });
            });
    }
}

include!("../../shared/adb/cockpit.rs");
