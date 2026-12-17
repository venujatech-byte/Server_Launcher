impl LauncherApp {
    fn show_toolbar(&mut self, ctx: &Context, p: &crate::theme::ThemePalette, listener_dialog_open: bool) {
        // ═════════════════════════════════════════════════════════════════════
        // TOP HEADER BAR (App Toolbar: Logo, search, action buttons)
        // ═════════════════════════════════════════════════════════════════════
        let header_fill = if p.bg_header == p.bg_main {
            p.bg_card
        } else {
            p.bg_header
        };
        egui::TopBottomPanel::top("top_header")
            .frame(
                Frame::none()
                    .fill(header_fill)
                    .inner_margin(egui::Margin {
                        left: (MACHINE_RAIL_WIDTH - 30.0) / 2.0,
                        right: 14.0,
                        top: 6.0,
                        bottom: 6.0,
                    }),
            )
            .show(ctx, |ui| {
                if listener_dialog_open { ui.disable(); }
                let header_center = ui.available_rect_before_wrap().center().x;
                let mut tabs_bounds = None;
                let header = ui.horizontal(|ui| {
                    let remote_host_opt = if self.selected_machine != "local" {
                        self.ssh_hosts.iter().find(|h| h.id == self.selected_machine).cloned()
                    } else {
                        None
                    };

                    // Left: App Icon + Server Launcher / Host title & status line
                    render_app_logo(ui, 30.0, header_fill);
                    ui.add_space(8.0);

                    if let Some(ref host) = remote_host_opt {
                        let (status, is_connecting) = {
                            let s = self.remote_connection_status.lock().unwrap().get(&host.id).cloned();
                            let c = self.remote_connecting.lock().unwrap().contains(&host.id);
                            (s, c)
                        };

                        if let (false, Some(Err(error))) = (is_connecting, status.as_ref()) {
                            let already_notified = self.notified_ssh_error.as_ref().is_some_and(
                                |(id, previous)| id == &host.id && previous == error,
                            );
                            if !already_notified {
                                self.notified_ssh_error = Some((host.id.clone(), error.clone()));
                                self.import_status_msg = Some((
                                    format!("SSH connection to {} failed: {error}", host.name),
                                    true,
                                    Instant::now(),
                                ));
                            }
                        } else {
                            self.notified_ssh_error = None;
                        }

                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                let name_width = ui.available_width().min(220.0);
                                let edit = ui.scope(|ui| {
                                    ui.set_max_width(name_width);
                                    ssh_identity_link(ui, RichText::new(&host.name).size(16.5).strong().color(p.text_primary),
                                        &host.name, p.bg_button_hover)
                                }).inner;
                                if edit {
                                    self.ssh_host_modal.open_edit(host);
                                }
                                ui.add_space(5.0);
                                if is_connecting {
                                    Frame::none()
                                        .fill(p.warning_subtle)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(999.0))
                                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new("○ Connecting...").size(10.0).color(p.warning));
                                        });
                                } else if let Some(Ok(ref info)) = status {
                                    Frame::none()
                                        .fill(p.success_subtle)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(999.0))
                                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                        .show(ui, |ui| {
                                            let badge_lbl = ui.label(
                                                RichText::new("● Online").size(10.0).strong().color(p.success),
                                            );
                                            badge_lbl.hover_tip(format!("Online: {}", info));
                                        });
                                } else if matches!(status, Some(Err(_))) {
                                    Frame::none()
                                        .fill(p.danger_subtle)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(999.0))
                                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new("○ Offline").size(10.0).color(p.danger));
                                        });
                                } else {
                                    Frame::none()
                                        .fill(p.bg_subtle)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(999.0))
                                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new("○ Idle").size(10.0).color(p.text_muted));
                                        });
                                }
                            });
                            ui.add_space(1.0);
                            let target_desc = format!(
                                "ssh://{}@{}:{} {}",
                                host.user,
                                host.host,
                                host.port,
                                if !host.remote_cwd.is_empty() {
                                    format!("(cwd: {})", host.remote_cwd)
                                } else {
                                    String::new()
                                }
                            );
                            ui.scope(|ui| {
                                ui.spacing_mut().interact_size.y = 0.0;
                                ui.spacing_mut().button_padding.y = 0.0;
                                ui.horizontal(|ui| {
                                    if ssh_identity_link(ui, RichText::new(&target_desc).size(11.5).color(p.text_muted),
                                        &target_desc, p.bg_button_hover)
                                    {
                                        self.ssh_host_modal.open_edit(host);
                                    }
                                    let reconnect = egui::Button::new(RichText::new(crate::lucide::REFRESH_CW).size(10.0))
                                        .small()
                                        .frame(false);
                                    if ui.add(reconnect).hover_tip("Reconnect SSH").clicked() {
                                        self.docker_page.reconnect_ssh(host);
                                        self.test_remote_host(host);
                                        self.trigger_remote_scan(host);
                                    }
                                });
                            });
                        });
                    } else {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Server Launcher")
                                    .size(16.5)
                                    .strong()
                                    .color(p.text_primary),
                            );
                            ui.add_space(1.0);
                            ui.label(
                                RichText::new(format!(
                                    "This PC · {} · {} servers",
                                    self.lan_ip,
                                    self.services.len()
                                ))
                                .size(11.5)
                                .color(p.text_muted),
                            );

                        });
                    }

                    let left_edge = ui.cursor().left() + 8.0;

                    // Right: Actions buttons in modern pill layout
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);

                        // Settings uses the same height as the adjacent actions.
                        let btn_settings = egui::Button::new(
                            RichText::new(crate::lucide::SETTINGS).size(10.5).color(p.text_secondary),
                        )
                        .fill(p.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(6.0))
                        .min_size(egui::vec2(22.0, 22.0));
                        if ui.add(btn_settings).hover_tip("Settings & Preferences (Ctrl+,)").clicked() {
                            self.settings_modal_open = true;
                        }
                        let logs_available = self.selected_machine == "local" || remote_host_opt.is_some();
                        let logs = ui.add_enabled(
                            logs_available,
                            egui::Button::new(RichText::new(crate::lucide::FILE_TEXT).size(10.5).color(p.text_secondary))
                                .fill(p.bg_button)
                                .stroke(Stroke::NONE)
                                .rounding(Rounding::same(6.0))
                                .min_size(egui::vec2(22.0, 22.0)),
                        ).hover_tip("Logs");
                        logs.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, logs_available, "Logs"));
                        if logs.clicked() {
                            use crate::launcher_logs::Machine;
                            let mut machines = vec![(Machine::Local, "This PC".into(),
                                self.services.iter().map(|service| service.config.name.clone()).collect())];
                            machines.extend(self.ssh_hosts.iter().map(|host| (
                                Machine::Remote(host.id.clone()), host.name.clone(), vec![host.name.clone()]
                            )));
                            self.logs_window.set_machines(machines);
                            if let Some(host) = &remote_host_opt {
                                self.logs_window.open(
                                    ctx, Machine::Remote(host.id.clone()), host.name.clone(),
                                    std::iter::once(host.name.clone()),
                                );
                            } else if self.selected_machine == "local" {
                                self.logs_window.open(
                                    ctx, Machine::Local, "This PC".into(),
                                    self.services.iter().map(|service| service.config.name.clone()),
                                );
                            }
                        }


                        if let Some(ref host) = remote_host_opt {
                            let open_count = self.desktop_sessions.open_count(&host.id);
                            let gui_label = if open_count == 0 { "GUI".to_owned() } else { format!("GUI ({open_count})") };
                            let gui = egui::Button::new(
                                RichText::new(format!("{} {gui_label} {}", crate::lucide::MONITOR, crate::lucide::CHEVRON_DOWN))
                                    .size(10.5)
                                    .strong()
                                    .color(p.text_secondary),
                            )
                            .fill(p.bg_button)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(999.0))
                            .min_size(egui::vec2(0.0, 22.0));
                            let gui = ui.add(gui).hover_tip(match open_count {
                                0 => "Remote desktop".to_owned(),
                                1 => "1 remote desktop session open".to_owned(),
                                count => format!("{count} remote desktop sessions open"),
                            });
                            let gui_popup = ui.make_persistent_id(("ssh_gui", &host.id));
                            if gui.clicked() {
                                ui.memory_mut(|memory| memory.toggle_popup(gui_popup));
                            }
                            egui::popup::popup_below_widget(
                                ui,
                                gui_popup,
                                &gui,
                                egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    use crate::remote_desktop::{credentials::DesktopProtocol, probe};
                                        ui.set_min_width(300.0);
                                        Frame::none()
                                            .fill(p.bg_card)
                                            .rounding(Rounding::same(10.0))
                                            .inner_margin(egui::Margin::same(8.0))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new(crate::lucide::MONITOR).size(12.0).color(p.info));
                                                    ui.label(RichText::new("REMOTE DESKTOP").size(10.0).strong().color(p.text_muted));
                                                    if open_count > 0 {
                                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                            ui.label(RichText::new(format!("{open_count} OPEN")).size(9.0).color(p.info));
                                                        });
                                                    }
                                                });
                                                ui.add_space(6.0);
                                                for protocol in DesktopProtocol::ALL {
                                                    let (status, detail) = probe::menu_status(
                                                        ui.ctx(),
                                                        host,
                                                        protocol,
                                                        &self.config_path,
                                                    );
                                                    let label = protocol.label();
                                                    let action_hint = if status == "○ Not configured" {
                                                        format!("Configure {label} to connect")
                                                    } else {
                                                        format!("Connect via {label}")
                                                    };
                                                    let (color, fill) = match status {
                                                        "● Reachable" => (p.success, p.success_subtle),
                                                        "◐ Unreachable" => (p.danger, p.danger_subtle),
                                                        _ => (p.text_muted, p.bg_button),
                                                    };
                                                    Frame::none()
                                                        .fill(p.bg_subtle)
                                                        .rounding(Rounding::same(8.0))
                                                        .inner_margin(egui::Margin::symmetric(7.0, 6.0))
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                                let action = egui::Button::new(
                                                                    RichText::new(format!("{}  {label}", crate::lucide::MONITOR))
                                                                        .size(11.0).strong().color(p.text_primary),
                                                                )
                                                                .fill(p.bg_button)
                                                                .stroke(Stroke::NONE)
                                                                .rounding(Rounding::same(7.0))
                                                                .min_size(egui::vec2(88.0, 29.0));
                                                                let connect = ui.add(action).hover_tip(action_hint).clicked();

                                                                let (test_label, tooltip) = match status {
                                                                    "○ Not configured" => ("Not configured", format!("Enable {label} in Edit to test the connection.")),
                                                                    "Checking…" => ("Checking…", format!("Checking the {label} handshake.")),
                                                                    "○ Not tested" => ("Test", format!("Check the {label} handshake.")),
                                                                    _ => (status, detail.map_or_else(
                                                                        || format!("Test {label} again"),
                                                                        |detail| format!("{detail}\nClick to test again."),
                                                                    )),
                                                                };
                                                                let test = ui.add_enabled(
                                                                    !matches!(status, "○ Not configured" | "Checking…"),
                                                                    egui::Button::new(RichText::new(test_label).size(10.5).color(color))
                                                                        .fill(fill)
                                                                        .stroke(Stroke::NONE)
                                                                        .rounding(Rounding::same(7.0))
                                                                        .min_size(egui::vec2(91.0, 27.0)),
                                                                ).on_disabled_hover_text(tooltip.as_str()).on_hover_text(tooltip.clone());
                                                                if test.clicked() {
                                                                    probe::test_from_menu(
                                                                        ui.ctx(), host, protocol, &self.config_path,
                                                                        Duration::from_secs(u64::from(self.ssh_probe_timeouts.connection_test_seconds.clamp(5, 120))),
                                                                    );
                                                                }

                                                                let settings = egui::Button::new(
                                                                    RichText::new(format!("{} Edit", crate::lucide::SETTINGS))
                                                                        .size(10.0).color(p.text_secondary),
                                                                )
                                                                .fill(p.bg_button)
                                                                .stroke(Stroke::NONE)
                                                                .rounding(Rounding::same(7.0))
                                                                .min_size(egui::vec2(54.0, 29.0));
                                                                let edit = ui.add(settings)
                                                                    .hover_tip(format!("Edit {label} connection settings"))
                                                                    .clicked();
                                                                if edit {
                                                                    self.ssh_host_modal.open_desktop(host, protocol);
                                                                    ui.memory_mut(|memory| memory.close_popup());
                                                                } else if connect {
                                                                    self.open_remote_desktop(ctx, host, protocol);
                                                                    ui.memory_mut(|memory| memory.close_popup());
                                                                }
                                                            });
                                                        });
                                                    ui.add_space(4.0);
                                                }
                                            });
                                },
                            );

                            let btn_ext = egui::Button::new(
                                RichText::new(format!("{} Terminal", crate::lucide::EXTERNAL_LINK))
                                    .size(10.5)
                                    .strong()
                                    .color(p.info),
                            )
                            .fill(p.bg_button)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(999.0))
                            .min_size(egui::vec2(76.0, 22.0));
                            if ui.add(btn_ext).hover_tip("Open desktop terminal connected via SSH").clicked() {
                                let _ = launch_external_ssh_terminal(host);
                            }

                            let power = egui::Button::new(
                                RichText::new(format!("{} Power {}", crate::lucide::POWER, crate::lucide::CHEVRON_DOWN))
                                    .size(10.5)
                                    .strong()
                                    .color(p.text_secondary),
                            )
                            .fill(p.bg_button)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(999.0))
                            .min_size(egui::vec2(0.0, 22.0));
                            let power = ui.add(power);
                            let popup_id = ui.make_persistent_id(("ssh_power", &host.id));
                            if power.clicked() {
                                ui.memory_mut(|memory| memory.toggle_popup(popup_id));
                            }
                            egui::popup::popup_below_widget(
                                ui,
                                popup_id,
                                &power,
                                egui::popup::PopupCloseBehavior::CloseOnClick,
                                |ui| {
                                    ui.set_min_width(96.0);
                                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                                    if ui.button(RichText::new(format!("{} Shut Down", crate::lucide::POWER))
                                        .size(11.5).color(p.danger)).clicked() {
                                        self.remote_shutdown_modal.open_for_host(host);
                                        ui.memory_mut(|memory| memory.close_popup());
                                    }
                                    if ui.button(RichText::new(format!("{} Restart", crate::lucide::REFRESH_CW))
                                        .size(11.5).color(p.warning)).clicked() {
                                        self.remote_reboot_modal.open_for_host(host);
                                        ui.memory_mut(|memory| memory.close_popup());
                                    }
                                },
                            );
                        }
                        if remote_host_opt.is_some() || self.selected_machine == "local" {
                            tabs_bounds = Some((left_edge, ui.cursor().right() - 8.0, remote_host_opt.is_some()));
                        }
                    });
                });
                if let Some((left, right, remote)) = tabs_bounds {
                    let tabs_width = 486.0;
                    let x = header_center - tabs_width * 0.5;
                    if x >= left && x + tabs_width <= right {
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(x, header.response.rect.center().y - 16.0),
                            egui::vec2(tabs_width, 32.0),
                        );
                        let mut tabs = ui.new_child(egui::UiBuilder::new()
                            .id_salt("header_workspace_tabs")
                            .max_rect(rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)));
                        self.render_sidebar_tabs_bar(&mut tabs, remote);
                    } else {
                        let width = ui.available_width().min(tabs_width);
                        ui.horizontal(|ui| {
                            ui.add_space(((ui.available_width() - width) * 0.5).max(0.0));
                            ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
                                ui.set_max_width(width);
                                self.render_sidebar_tabs_bar(ui, remote);
                            });
                        });
                    }
                }
            });
    }
}
