use super::*;

include!("../../../shared/app/service_files.rs");

fn service_toolbar_button(icon: &str, label: &str, fill: Color32, color: Color32) -> egui::Button<'static> {
    let text = if label.is_empty() { icon.to_owned() } else { format!("{icon} {label}") };
    egui::Button::new(RichText::new(text).size(11.0).color(color))
        .fill(fill)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(7.0))
        .min_size(egui::vec2(26.0, 26.0))
}

fn service_aligned_label(
    ui: &mut Ui,
    width: f32,
    height: f32,
    text: RichText,
    right: bool,
) -> egui::Response {
    let layout = if right {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    ui.allocate_ui_with_layout(egui::vec2(width, height), layout, |ui| {
        ui.add(egui::Label::new(text).truncate().selectable(false))
    }).inner
}

fn windows_startup_label(mode: &str) -> &str {
    match mode {
        "" => "Unknown",
        mode => mode,
    }
}

impl LauncherApp {
    // ═════════════════════════════════════════════════════════════════════════
    // SYSTEMD TAB: Services List, Controller, and Journalctl Viewer
    // ═════════════════════════════════════════════════════════════════════════
    pub(in crate::app) fn render_systemd_left_panel(&mut self, ui: &mut Ui, host_id: Option<&str>) {
        let host = host_id.unwrap_or("local");
        if self.systemd_selection_host != host {
            let previous_host = std::mem::replace(&mut self.systemd_selection_host, host.to_owned());
            if let Some(unit) = self.selected_service.take() {
                self.systemd_host_selections.insert(previous_host, unit);
            }
            self.selected_service = self.systemd_host_selections.remove(host);
            self.systemd_tab = SystemdTab::Status;
            self.service_action_msg = None;
            *self.remote_service_action_msg.lock().unwrap() = None;
            self.systemd_file_status_msg = None;
        }
        let p = self.palette();
        let local_windows = cfg!(windows) && host_id.is_none();
        let user_mode = if let Some(hid) = host_id {
            *self
                .remote_services_user
                .entry(hid.to_string())
                .or_insert(true)
        } else {
            self.local_services_user
        };
        let host_opt = host_id.and_then(|hid| self.ssh_hosts.iter().find(|h| h.id == hid).cloned());
        let s_key =
            host_id.map(|hid| format!("{}:{}", hid, if user_mode { "user" } else { "system" }));

        ui.set_width(ui.available_width());
        ui.set_max_width(ui.available_width());
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.set_max_width(ui.available_width());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                if local_windows {
                    ui.label(RichText::new(crate::lucide::SETTINGS).size(13.0).color(p.accent));
                }
                ui.label(
                    RichText::new(if local_windows {
                        "Windows services"
                    } else {
                        "Systemd services"
                    })
                    .size(12.0)
                    .strong()
                    .color(p.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_new = egui::Button::new(
                        RichText::new(format!("{} New service", crate::lucide::PLUS))
                            .size(11.0)
                            .color(p.accent_text),
                    )
                    .fill(p.accent)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(0.0, 24.0));
                    if local_windows {
                        if ui.add(service_toolbar_button(crate::lucide::REFRESH_CW, "", p.bg_button, p.text_secondary))
                            .hover_tip("Refresh Windows services").clicked()
                        {
                            self.trigger_local_services_list(false);
                        }
                        let console_label = if ui.available_width() >= 135.0 { "Services console" } else { "" };
                        if ui.add(service_toolbar_button(crate::lucide::EXTERNAL_LINK, console_label, p.bg_button, p.text_secondary))
                            .hover_tip("Open Windows Services console").clicked()
                        {
                            if let Err(error) = std::process::Command::new("mmc.exe").arg("services.msc").spawn() {
                                self.service_action_msg = Some(format!("Could not open the Services console: {error}"));
                            }
                        }
                    } else if ui.add(btn_new).clicked() {
                        self.systemd_modal.open();
                        self.systemd_modal.def.is_user = user_mode;
                    }
                });
            });

            ui.add_space(6.0);

            if !local_windows {
                // Scope & Refresh Row
                ui.horizontal(|ui| {
                    ui.set_min_height(26.0);
                    if !local_windows {
                        let user_btn = egui::Button::new(RichText::new("User (--user)").size(10.5).color(
                                if user_mode {
                                    p.accent
                            } else {
                                p.text_secondary
                            },
                        ))
                        .fill(if user_mode {
                            p.accent_subtle
                        } else {
                            p.bg_button
                        })
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(0.0, 24.0));
                        if ui
                            .add_enabled(!cfg!(windows) || host_id.is_some(), user_btn)
                            .clicked()
                        {
                            if let Some(hid) = host_id {
                                self.remote_services_user.insert(hid.to_string(), true);
                                if let Some(host) = &host_opt {
                                    self.trigger_remote_services_list(host, true);
                                }
                            } else {
                                self.local_services_user = true;
                                self.trigger_local_services_list(true);
                            }
                        }

                        let sys_btn =
                            egui::Button::new(RichText::new("System").size(10.5).color(if !user_mode {
                                p.accent
                            } else {
                                p.text_secondary
                            }))
                            .fill(if !user_mode {
                                p.accent_subtle
                            } else {
                                p.bg_button
                            })
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(8.0))
                            .min_size(egui::vec2(0.0, 24.0));
                        if ui.add(sys_btn).clicked() {
                            if let Some(hid) = host_id {
                                self.remote_services_user.insert(hid.to_string(), false);
                                if let Some(host) = &host_opt {
                                    self.trigger_remote_services_list(host, false);
                                }
                            } else {
                                self.local_services_user = false;
                                self.trigger_local_services_list(false);
                            }
                        }

                    }

                    if !local_windows && host_id.is_none() && !self.local_sudo_password.is_empty() {
                        ui.add_space(4.0);
                        if ui
                            .button(
                                RichText::new(format!(
                                    "{} Sudo [{}]",
                                    crate::lucide::KEY,
                                    crate::lucide::X
                                ))
                                .size(10.0)
                                .color(p.success),
                            )
                            .hover_tip("Sudo password cached for this session. Click to clear/forget.")
                            .clicked()
                        {
                            self.local_sudo_password.clear();
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_ref = egui::Button::new(
                            RichText::new(crate::lucide::REFRESH_CW)
                                .size(11.0)
                                .color(p.text_secondary),
                        )
                        .fill(p.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(6.0));
                        if ui
                            .add_sized([24.0, 24.0], btn_ref)
                            .hover_tip("Refresh services list")
                            .clicked()
                        {
                            if host_id.is_some() {
                                if let Some(host) = &host_opt {
                                    self.trigger_remote_services_list(host, user_mode);
                                }
                            } else {
                                self.trigger_local_services_list(user_mode);
                            }
                        }
                    });
                });

                ui.add_space(6.0);
            }

            // Auto-load services on first open
            if host_id.is_none() && !self.local_services_loaded {
                self.local_services_loaded = true;
                self.trigger_local_services_list(self.local_services_user);
            } else if let (Some(host), Some(ref key)) = (&host_opt, &s_key) {
                let has_cached = self
                    .remote_services
                    .lock()
                    .map(|m| m.contains_key(key))
                    .unwrap_or(false);
                let is_in_flight = self
                    .remote_services_in_flight
                    .lock()
                    .map(|s| s.contains(key))
                    .unwrap_or(false);
                if !has_cached && !is_in_flight {
                    self.trigger_remote_services_list(host, user_mode);
                }
            }

            // Sync local services cache if available
            if host_id.is_none() {
                if let Ok(cache) = self.local_services_cache.lock() {
                    if let Some(list) = cache.get(&user_mode) {
                        self.local_services = list.clone();
                    }
                }
            }

            // A visible search surface with muted hint text.
            Frame::none()
                .fill(p.bg_button)
                .stroke(Stroke::new(1.0_f32, p.border))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(crate::lucide::SEARCH)
                                .size(11.0)
                                .color(p.text_muted),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.service_search_query)
                                .font(egui::FontId::proportional(11.5))
                                .text_color(p.text_secondary)
                                .hint_text(RichText::new("Filter services…").color(p.text_muted))
                                .frame(false)
                                .margin(egui::Vec2::ZERO)
                                .clip_text(true)
                                .desired_width(ui.available_width()),
                        );
                    });
                });

            ui.add_space(8.0);

            let q = self.service_search_query.trim().to_lowercase();
            let services_list: Vec<SystemdService> = if let Some(ref key) = s_key {
                self.remote_services
                    .lock()
                    .map(|m| m.get(key).cloned().unwrap_or_default())
                    .unwrap_or_default()
            } else {
                self.local_services_cache
                    .lock()
                    .map(|m| m.get(&user_mode).cloned().unwrap_or_default())
                    .unwrap_or_else(|_| self.local_services.clone())
            };

            let is_services_loading = if let Some(ref k) = s_key {
                self.remote_services_in_flight
                    .lock()
                    .map(|s| s.contains(k))
                    .unwrap_or(false)
            } else {
                self.local_services_in_flight
                    .lock()
                    .map(|s| s.contains(&user_mode))
                    .unwrap_or(false)
            };

            let filtered_services: Vec<SystemdService> = services_list
                .into_iter()
                .filter(|s| {
                    q.is_empty()
                        || s.name.to_lowercase().contains(&q)
                        || s.description.to_lowercase().contains(&q)
                        || s.sub_state.to_lowercase().contains(&q)
                })
                .collect();

            if filtered_services.is_empty() {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    if is_services_loading {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Loading services...")
                                .size(12.0)
                                .color(p.text_muted),
                        );
                    } else if let Some(ref key) = s_key {
                        let err_opt = self
                            .remote_services_errors
                            .lock()
                            .ok()
                            .and_then(|e| e.get(key).cloned())
                            .filter(|e| !e.is_empty()); // skip empty error strings
                        if let Some(err) = err_opt {
                            ui.label(
                                RichText::new(format!(
                                    "{} Failed to load services",
                                    crate::lucide::ALERT_TRIANGLE
                                ))
                                .size(12.0)
                                .strong()
                                .color(p.danger),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new(&err).size(11.0).color(p.danger));
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!(
                                    "Click '{}' to retry.",
                                    crate::lucide::REFRESH_CW
                                ))
                                .size(11.0)
                                .color(p.text_muted),
                            );
                        } else {
                            ui.label(
                                RichText::new("No services found")
                                    .size(12.0)
                                    .color(p.text_muted),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "Click '{}' to refresh or switch scope (User / System).",
                                    crate::lucide::REFRESH_CW
                                ))
                                .size(11.0)
                                .color(p.text_muted),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("No services found")
                                .size(12.0)
                                .color(p.text_muted),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "Click '{}' to scan or switch scope.",
                                crate::lucide::REFRESH_CW
                            ))
                            .size(11.0)
                            .color(p.text_muted),
                        );
                    }
                });
                return;
            }

            ui.spacing_mut().item_spacing.y = 8.0;
            ScrollArea::vertical()
                .id_salt(("systemd_services_scroll", host_id, user_mode))
                .auto_shrink([false, false])
                .show_rows(ui, 54.0, filtered_services.len(), |ui, row_range| {
                    ui.set_width(ui.available_width());
                    ui.set_max_width(ui.available_width());
                    let mut selected = None;

                    for idx in row_range {
                        let s = &filtered_services[idx];
                        let is_active = s.is_active();
                        let is_failed = s.is_failed();
                        let is_selected = self.selected_service.as_deref() == Some(&s.name);

                        let card_resp = ui
                            .push_id(("service_card", host_id, user_mode, &s.name), |ui| {
                                Frame::none()
                                    .fill(if is_selected {
                                        p.bg_card_active
                                    } else {
                                        p.bg_card
                                    })
                                    .stroke(Stroke::NONE)
                                    .rounding(Rounding::same(10.0))
                                    .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.set_max_width(ui.available_width());
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                                        ui.spacing_mut().interact_size.y = 18.0;
                                        ui.set_min_height(38.0);
                                        ui.horizontal(|ui| {
                                            ui.set_min_height(20.0);
                                            let colour = if is_active {
                                                p.success
                                            } else if is_failed {
                                                p.danger
                                            } else {
                                                p.text_muted
                                            };
                                            let status_width = 68.0;
                                            let (dot, _) = ui.allocate_exact_size(
                                                egui::vec2(status_width, 8.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                egui::pos2(dot.left() + 4.0, dot.center().y),
                                                3.0,
                                                colour,
                                            );
                                            let name_width = (ui.available_width()
                                                - status_width
                                                - ui.spacing().item_spacing.x)
                                                .max(0.0);
                                            ui.add_sized(
                                                [name_width, 20.0],
                                                egui::Label::new(RichText::new(&s.name).size(11.5).strong()
                                                    .color(if is_selected { p.accent } else { p.text_primary }))
                                                    .truncate().halign(egui::Align::Center),
                                            ).hover_tip(&s.name);
                                            ui.add_sized(
                                                [status_width, 20.0],
                                                egui::Label::new(RichText::new(&s.sub_state).size(10.5).color(colour))
                                                    .truncate().halign(egui::Align::Max),
                                            ).hover_tip(&s.sub_state);
                                        });
                                        let description = if s.description.is_empty()
                                            || s.description == s.name
                                        {
                                            format!(
                                                "{} service · {}",
                                                if user_mode { "User" } else { "System" },
                                                s.load_state
                                            )
                                        } else {
                                            s.description.clone()
                                        };
                                        let description_width = ui.available_width();
                                        ui.add_sized(
                                            [description_width, 15.0],
                                            egui::Label::new(RichText::new(&description).size(10.5).color(p.text_muted))
                                                .truncate().halign(egui::Align::Center),
                                        ).hover_tip(&description);
                                    })
                            })
                            .inner;

                        let whole_card_click = ui.interact(
                            card_resp.response.rect,
                            card_resp.response.id.with("whole_card_click"),
                            egui::Sense::click(),
                        );
                        if whole_card_click.clicked() {
                            selected = Some(s.name.clone());
                        }
                        if whole_card_click.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                    }

                    if let Some(unit) = selected {
                        self.select_systemd_unit(&unit, user_mode, host_opt.as_ref());
                    }
                });
        });
    }

    pub(in crate::app) fn render_systemd_right_panel(
        &mut self,
        ui: &mut Ui,
        host_id: Option<&str>,
    ) {
        let p = self.palette();
        let local_windows = cfg!(windows) && host_id.is_none();
        let user_mode = if let Some(hid) = host_id {
            *self
                .remote_services_user
                .entry(hid.to_string())
                .or_insert(true)
        } else {
            self.local_services_user
        };
        let host_opt = host_id.and_then(|hid| self.ssh_hosts.iter().find(|h| h.id == hid).cloned());
        let s_key =
            host_id.map(|hid| format!("{}:{}", hid, if user_mode { "user" } else { "system" }));

        let services_list: Vec<SystemdService> = if let Some(ref key) = s_key {
            self.remote_services
                .lock()
                .map(|m| m.get(key).cloned().unwrap_or_default())
                .unwrap_or_default()
        } else {
            self.local_services_cache
                .lock()
                .unwrap()
                .get(&user_mode)
                .cloned()
                .unwrap_or_default()
        };

        let selected_unit = self.selected_service.clone();
        let detail_key = selected_unit
            .as_ref()
            .map(|unit| format!("{}:{}:{}", host_id.unwrap_or("local"), unit, user_mode));
        if let (Some(unit), Some(key)) = (&selected_unit, &detail_key) {
            if self
                .service_details_cache
                .get(key)
                .is_none_or(|(_, time)| time.elapsed() >= Duration::from_secs(5))
            {
                self.queue_systemd_action(
                    PendingSudoAction::InspectUnit {
                        unit: unit.clone(),
                        user_mode,
                    },
                    host_opt.as_ref(),
                    None,
                );
            }
        }
        let service_opt = detail_key
            .as_ref()
            .and_then(|key| {
                self.service_details_cache
                    .get(key)
                    .map(|(service, _)| service.clone())
            })
            .or_else(|| {
                selected_unit.as_ref().and_then(|unit| {
                    services_list
                        .iter()
                        .find(|service| &service.name == unit)
                        .cloned()
                })
            });

        match service_opt {
            Some(s) => {
                let is_active = s.is_active();
                let is_failed = s.is_failed();

                let control_key = PendingSudoAction::ServiceAction {
                    unit: s.name.clone(),
                    action: "start",
                    user_mode,
                }
                .key(host_id);
                let is_action_in_flight = self
                    .systemd_actions_in_flight
                    .lock()
                    .unwrap()
                    .contains(&control_key);
                let journal_key = PendingSudoAction::ReadJournal {
                    unit: s.name.clone(),
                    user_mode,
                }
                .key(host_id);
                let is_journal_in_flight = self
                    .systemd_actions_in_flight
                    .lock()
                    .unwrap()
                    .contains(&journal_key);
                let local_j_key =
                    format!("{}:{}", s.name, if user_mode { "user" } else { "system" });
                let j_key = host_id.map(|host| {
                    format!(
                        "{}:{}:{}",
                        host,
                        s.name,
                        if user_mode { "user" } else { "system" }
                    )
                });

                // Auto-fetch journal logs on first selection if not yet loaded
                if let (Some(host), Some(ref jk)) = (&host_opt, &j_key) {
                    let has_logs = self
                        .remote_journal_logs
                        .lock()
                        .map(|m| m.contains_key(jk))
                        .unwrap_or(false);
                    if !has_logs && !is_journal_in_flight {
                        self.trigger_remote_journal_fetch(host, &s.name, user_mode);
                    }
                } else if host_id.is_none() {
                    let has_logs = self
                        .local_journal_logs
                        .lock()
                        .map(|m| m.contains_key(&local_j_key))
                        .unwrap_or(false);
                    if !has_logs && !is_journal_in_flight {
                        self.trigger_local_journal_fetch(&s.name, user_mode);
                    }
                }

                ui.vertical(|ui| {
                    // Header Bar
                    Frame::none()
                        .fill(p.bg_card)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(14.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(crate::lucide::SYSTEMD).size(14.0).color(p.accent));
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        let name_width = (ui.available_width() - 128.0).max(0.0);
                                        service_aligned_label(ui, name_width, 22.0,
                                            RichText::new(&s.name).size(15.0).strong().color(p.text_primary),
                                            false,
                                        ).hover_tip(&s.name);
                                        let status_tag = if local_windows {
                                            RichText::new(&s.sub_state).size(11.0).strong().color(if is_active { p.success } else { p.text_secondary })
                                        } else if is_active {
                                            RichText::new(format!("{} Active (Running)", crate::lucide::CHECK)).size(11.0).strong().color(p.success)
                                        } else if is_failed {
                                            RichText::new(format!("{} Failed", crate::lucide::X)).size(11.0).strong().color(p.danger)
                                        } else {
                                            RichText::new(format!("{} Inactive", crate::lucide::CIRCLE)).size(11.0).color(p.text_muted)
                                        };
                                        let status_width = ui.available_width();
                                        service_aligned_label(ui, status_width, 22.0, status_tag, true);
                                    });

                                    ui.label(
                                        RichText::new(if local_windows {
                                            format!("Startup: {}", windows_startup_label(&s.load_state))
                                        } else { format!(
                                            "Load: {} | Sub: {} | Scope: {}",
                                            s.load_state,
                                            s.sub_state,
                                            if user_mode { "User (--user)" } else { "System" }
                                        ) })
                                        .size(11.0)
                                        .color(p.text_muted),
                                    );

                                    if !s.description.is_empty() {
                                        ui.label(RichText::new(&s.description).size(11.0).color(p.text_secondary));
                                    }
                                });
                            });

                            ui.add_space(8.0);

                            // Control buttons row:
                            // - if running: only show stop; if stopped: only show start
                            // - if disabled: only show enable; if enabled: only show disable
                            let is_enabled = if local_windows { None } else {
                                self.get_or_query_service_enabled(&s.name, user_mode, host_opt.as_ref())
                            };
                            let mut action_to_run = None;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if is_action_in_flight {
                                    ui.spinner();
                                    ui.add_space(4.0);
                                    ui.label(RichText::new("Executing action…").size(11.0).color(p.accent));
                                } else {
                                    if local_windows {
                                        egui::ScrollArea::horizontal()
                                            .id_salt("windows_service_controls")
                                            .auto_shrink([true, true])
                                            .show(ui, |ui| ui.horizontal(|ui| {
                                                ui.spacing_mut().interact_size.y = 26.0;
                                                ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                ui.visuals_mut().widgets.inactive.weak_bg_fill = p.bg_button;
                                                ui.visuals_mut().widgets.inactive.rounding = Rounding::same(7.0);
                                                ui.visuals_mut().widgets.hovered.rounding = Rounding::same(7.0);
                                                ui.visuals_mut().widgets.active.rounding = Rounding::same(7.0);
                                                let state = s.sub_state.as_str();
                                                let disabled = s.load_state == "Disabled";
                                                for (icon, label, action, available) in [
                                                    (crate::lucide::PLAY_FILLED, "Start", "start", state == "Stopped" && !disabled),
                                                    (crate::lucide::STOP_FILLED, "Stop", "stop", matches!(state, "Running" | "Paused")),
                                                    (crate::lucide::REFRESH_CW, "Restart", "restart", state == "Running" && !disabled),
                                                    (crate::lucide::PLAY, "Resume", "resume", state == "Paused"),
                                                ] {
                                                    let (fill, color) = match action {
                                                        "start" if available => (p.accent, p.accent_text),
                                                        "stop" if available => (p.danger_subtle, p.danger),
                                                        _ => (p.bg_button, p.text_secondary),
                                                    };
                                                    if ui.add_enabled(available, service_toolbar_button(icon, label, fill, color)).clicked() {
                                                        action_to_run = Some(action);
                                                    }
                                                }
                                                egui::ComboBox::from_id_salt(("windows_startup", &s.name))
                                                    .selected_text(RichText::new(format!("{} {}", crate::lucide::SETTINGS, windows_startup_label(&s.load_state))).size(11.0))
                                                    .width(92.0)
                                                    .show_ui(ui, |ui| {
                                                        for (mode, action) in [("Automatic", "enable"), ("Manual", "manual"), ("Disabled", "disable")] {
                                                            if ui.selectable_label(s.load_state == mode, windows_startup_label(mode)).clicked() && s.load_state != mode {
                                                                action_to_run = Some(action);
                                                            }
                                                        }
                                                    });
                                            }));
                                    } else {
                                        if is_active {
                                            let btn_stop = egui::Button::new(RichText::new(format!("{} Stop", crate::lucide::STOP_FILLED)).size(11.0).color(Color32::WHITE))
                                                .fill(p.danger)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(76.0, 26.0));
                                            if ui.add(btn_stop).clicked() {
                                                action_to_run = Some("stop");
                                            }
                                        } else {
                                            let btn_start = egui::Button::new(RichText::new(format!("{} Start", crate::lucide::PLAY_FILLED)).size(11.0).color(p.accent_text))
                                                .fill(p.accent)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(76.0, 26.0));
                                            if ui.add(btn_start).clicked() {
                                                action_to_run = Some("start");
                                            }
                                        }

                                        let btn_restart = egui::Button::new(RichText::new(format!("{} Restart", crate::lucide::REFRESH_CW)).size(11.0).color(p.text_primary))
                                            .fill(p.bg_button)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(999.0))
                                            .min_size(egui::vec2(86.0, 26.0));
                                        if ui.add(btn_restart).clicked() {
                                            action_to_run = Some("restart");
                                        }

                                        if is_enabled == Some(true) {
                                            let btn_disable = egui::Button::new(RichText::new(format!("{} Disable", crate::lucide::X)).size(11.0).color(p.text_primary))
                                                .fill(p.bg_button)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(86.0, 26.0));
                                            if ui.add(btn_disable).clicked() {
                                                action_to_run = Some("disable");
                                            }
                                        } else {
                                            let btn_enable = egui::Button::new(RichText::new(format!("{} Enable", crate::lucide::CHECK)).size(11.0).color(p.text_primary))
                                                .fill(p.bg_button)
                                                .stroke(Stroke::NONE)
                                                .rounding(Rounding::same(999.0))
                                                .min_size(egui::vec2(86.0, 26.0));
                                            if ui.add_enabled(is_enabled.is_some(), btn_enable).hover_tip("Enable at startup; available after querying the unit state").clicked() {
                                                action_to_run = Some("enable");
                                            }
                                        }

                                        let btn_reload = egui::Button::new(RichText::new(format!("{} Reload Daemon", crate::lucide::REFRESH_CW)).size(11.0).color(p.text_secondary))
                                            .fill(p.bg_button)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(999.0))
                                            .min_size(egui::vec2(120.0, 26.0));
                                        if ui.add(btn_reload).clicked() {
                                            action_to_run = Some("daemon-reload");
                                        }
                                    }
                                }
                            });

                            if let Some(action) = action_to_run {
                                self.queue_systemd_action(PendingSudoAction::ServiceAction { unit: s.name.clone(), action, user_mode }, host_opt.as_ref(), None);
                            }
                        });

                    let action_msg = if host_id.is_some() {
                        self.remote_service_action_msg.lock().ok().and_then(|m| m.clone())
                    } else {
                        self.service_action_msg.clone()
                    };

                    if let Some(msg) = &action_msg {
                        ui.add_space(6.0);
                        Frame::none()
                            .fill(p.bg_subtle)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(msg).size(11.0).color(p.accent));
                            });
                    }

                    ui.add_space(8.0);

                    // ═════════════════════════════════════════════════════════
                    // SystemMD Tabs: [ Status ] [ Files & Drop-ins ] [ Dependencies ]
                    // ═════════════════════════════════════════════════════════
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let tabs = [
                            (SystemdTab::Status, format!("{} Status", crate::lucide::ACTIVITY)),
                            (SystemdTab::Files, format!("{} Files & Drop-ins", crate::lucide::FILE_CODE)),
                            (SystemdTab::Dependencies, format!("{} Dependencies", crate::lucide::LAYERS)),
                        ];
                        for (tab, label) in tabs {
                            if local_windows && tab == SystemdTab::Files { continue; }
                            let is_sel = self.systemd_tab == tab;
                            let btn = egui::Button::new(
                                RichText::new(label)
                                    .size(11.5)
                                    .strong()
                                    .color(if is_sel { p.accent_text } else { p.text_secondary }),
                            )
                            .fill(if is_sel { p.accent } else { p.bg_button })
                            .stroke(if is_sel { Stroke::NONE } else { Stroke::new(1.0_f32, p.border.gamma_multiply(0.5)) })
                            .rounding(Rounding::same(999.0))
                            .min_size(egui::vec2(86.0, 26.0));
                            if ui.add(btn).clicked() {
                                self.systemd_tab = tab;
                            }
                        }
                    });

                    ui.add_space(8.0);

                    let tab = if local_windows && self.systemd_tab == SystemdTab::Files { SystemdTab::Status } else { self.systemd_tab };
                    match tab {
                        SystemdTab::Status => {
                            // Journalctl Logs Viewer
                            ui.horizontal(|ui| {
                                ui.set_min_height(24.0);
                                ui.spacing_mut().interact_size.y = 24.0;
                                ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
                                ui.visuals_mut().widgets.inactive.weak_bg_fill = p.bg_button;
                                ui.visuals_mut().widgets.inactive.rounding = Rounding::same(6.0);
                                ui.visuals_mut().widgets.hovered.rounding = Rounding::same(6.0);
                                ui.visuals_mut().widgets.active.rounding = Rounding::same(6.0);
                                let title_width = (ui.available_width() - 232.0 - if is_journal_in_flight { 24.0 } else { 0.0 }).max(0.0);
                                service_aligned_label(ui, title_width, 24.0, RichText::new(if local_windows { "Service events" } else { "Service logs" }).size(11.5).strong().color(p.text_muted), false);
                                if is_journal_in_flight {
                                    ui.add_space(4.0);
                                    ui.spinner();
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let btn_ref_log = egui::Button::new(RichText::new(format!("{} {}", crate::lucide::REFRESH_CW, if local_windows { "Refresh Events" } else { "Refresh Logs" })).size(11.0).color(p.text_secondary))
                                        .fill(p.bg_button).stroke(Stroke::NONE).rounding(Rounding::same(6.0));
                                    if ui.add_sized([104.0, 24.0], btn_ref_log).clicked() {
                                        if let Some(host) = &host_opt {
                                            self.trigger_remote_journal_fetch(host, &s.name, user_mode);
                                        } else {
                                            self.trigger_local_journal_fetch(&s.name, user_mode);
                                        }
                                        self.last_journal_refresh = Instant::now();
                                    }

                                    // Refresh Interval Dropdown
                                    let prev_interval = self.journal_refresh_interval;
                                    let interval_label = match self.journal_refresh_interval {
                                        0 => format!("{} Auto: Off", crate::lucide::CLOCK),
                                        secs => format!("{} Auto: {}s", crate::lucide::CLOCK, secs),
                                    };
                                    ui.allocate_ui_with_layout(egui::vec2(108.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                        egui::ComboBox::from_id_salt("journal_refresh_interval_combo")
                                            .selected_text(RichText::new(interval_label).size(11.0).color(p.text_secondary))
                                            .width(108.0).height(216.0).wrap_mode(egui::TextWrapMode::Truncate)
                                            .show_ui(ui, |ui| {
                                                ui.spacing_mut().interact_size.y = 24.0;
                                                ui.spacing_mut().item_spacing.y = 2.0;
                                                ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
                                                ui.visuals_mut().selection.bg_fill = p.accent_subtle;
                                                ui.visuals_mut().selection.stroke = Stroke::new(1.0_f32, p.accent);
                                                ui.visuals_mut().widgets.hovered.weak_bg_fill = p.bg_button_hover;
                                                for (seconds, label) in [(0, "Off (Manual)"), (1, "Every 1s"), (2, "Every 2s"), (5, "Every 5s"), (10, "Every 10s"), (30, "Every 30s"), (60, "Every 60s")] {
                                                    let selected = self.journal_refresh_interval == seconds;
                                                    ui.selectable_value(&mut self.journal_refresh_interval, seconds,
                                                        RichText::new(label).size(11.5).color(if selected { p.accent } else { p.text_secondary }));
                                                }
                                            });
                                    });
                                    if self.journal_refresh_interval != prev_interval {
                                        self.last_journal_refresh = Instant::now();
                                        self.persist_config();
                                    }
                                });
                            });

                            // Auto-refresh timer check
                            let journal_auth_error = if let Some(key) = &j_key {
                                self.remote_journal_logs.lock().unwrap().get(key).is_some_and(|logs| crate::systemd::needs_sudo_password(logs))
                            } else {
                                self.local_journal_logs.lock().unwrap().get(&local_j_key).is_some_and(|logs| crate::systemd::needs_sudo_password(logs))
                            };
                            if self.journal_refresh_interval > 0 && !journal_auth_error {
                                let next_refresh = Duration::from_secs(self.journal_refresh_interval as u64)
                                    .saturating_sub(self.last_journal_refresh.elapsed());
                                ui.ctx().request_repaint_after(next_refresh.max(Duration::from_millis(1000)));
                                if self.last_journal_refresh.elapsed() >= Duration::from_secs(self.journal_refresh_interval as u64) {
                                    self.last_journal_refresh = Instant::now();
                                    if let Some(host) = &host_opt {
                                        self.trigger_remote_journal_fetch(host, &s.name, user_mode);
                                    } else {
                                        self.trigger_local_journal_fetch(&s.name, user_mode);
                                    }
                                }
                            }

                            ui.add_space(4.0);

                            let display_logs = if let Some(ref jk) = j_key {
                                self.remote_journal_logs.lock().map(|m| m.get(jk).cloned()).unwrap_or(None).unwrap_or_else(|| {
                                    if is_journal_in_flight {
                                        "Fetching logs from remote host...".to_string()
                                    } else {
                                        format!("No journal logs received yet. Click '{} Refresh Logs'.", crate::lucide::REFRESH_CW)
                                    }
                                })
                            } else {
                                let local_key = format!("{}:{}", s.name, if user_mode { "user" } else { "system" });
                                self.local_journal_logs.lock().map(|m| m.get(&local_key).cloned()).unwrap_or(None).unwrap_or_else(|| {
                                    if is_journal_in_flight {
                                        if local_windows { "Fetching service events..." } else { "Fetching journal logs in background..." }.to_string()

                                    } else {
                                        if local_windows { "Click Refresh Events to load service events.".into() } else { format!("No journal logs recorded yet. Click '{} Refresh Logs'.", crate::lucide::REFRESH_CW) }
                                    }
                                })
                            };

                            let log_h = (ui.available_height() - 16.0).max(0.0);
                            Frame::none()
                                .fill(p.terminal_bg)
                                .stroke(Stroke::NONE)
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                .show(ui, |ui| {
                                    ui.set_height(log_h);
                                    ScrollArea::vertical()
                                        .id_salt("journalctl_scroll")
                                        .max_height(log_h)
                                        .stick_to_bottom(true)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if display_logs.trim().is_empty() {
                                                ui.label(RichText::new(if local_windows { "No matching events in the latest 1,000 Service Control Manager records." } else { "No journal logs recorded for this service." }).size(11.5).color(p.text_muted));
                                            } else {
                                                ui.label(
                                                    RichText::new(&display_logs)
                                                        .size(11.0)
                                                        .monospace()
                                                        .color(p.log_stdout),
                                                );
                                            }
                                        });
                                });
                        }
                        SystemdTab::Files => {
                            self.render_systemd_files_tab(ui, &s, user_mode, host_opt.as_ref());
                        }
                        SystemdTab::Dependencies => {
                            self.render_systemd_dependencies_tab(ui, &s, user_mode, host_opt.as_ref(), &services_list);
                        }
                    }
                });
            }
            None => {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.22).min(100.0));
                    Frame::none().fill(p.bg_card).stroke(Stroke::NONE).rounding(Rounding::same(14.0))
                        .inner_margin(egui::Margin::same(20.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width().min(380.0));
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new(crate::lucide::SYSTEMD).size(24.0).color(p.accent));
                                ui.label(RichText::new(if selected_unit.is_some() { "Loading service details…" } else { "Select a service" }).size(14.0).strong().color(p.text_primary));
                                if let Some(message) = if host_id.is_some() { self.remote_service_action_msg.lock().ok().and_then(|message| message.clone()) } else { self.service_action_msg.clone() } {
                                    ui.label(RichText::new(message).size(11.5).color(p.warning));
                                }
                                ui.label(RichText::new("Choose a service from the list to view its status, logs and controls.")
                                    .size(11.5).color(p.text_muted));
                            });
                        });
                });
            }
        }
    }

    pub(in crate::app) fn render_systemd_dependencies_tab(
        &mut self,
        ui: &mut Ui,
        s: &SystemdService,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
        services_list: &[SystemdService],
    ) {
        let p = self.palette();
        let local_windows = cfg!(windows) && host_opt.is_none();
        let (deps, is_deps_loading) =
            self.load_systemd_unit_dependencies(&s.name, user_mode, host_opt);

        let mut navigate_to_unit: Option<String> = None;

        // Top Toolbar
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(24.0);
            ui.spacing_mut().interact_size.y = 24.0;
            ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
            // History Back button
            if let Some(prev) = self.systemd_deps_history.last() {
                let btn_back = egui::Button::new(
                    RichText::new(format!("{} Back", crate::lucide::ARROW_LEFT))
                        .size(11.0)
                        .strong()
                        .color(p.accent_text),
                )
                .fill(p.accent)
                .rounding(Rounding::same(999.0));
                if ui
                    .add(btn_back)
                    .hover_tip(format!("Back to {}", prev))
                    .clicked()
                {
                    let prev_unit = self.systemd_deps_history.pop().unwrap();
                    self.select_systemd_unit(&prev_unit, user_mode, host_opt);
                    return;
                }
            }

            if is_deps_loading {
                ui.spinner();
            }

            // Visible filter surface with the same compact sizing as the view controls.
            Frame::none()
                .fill(p.bg_button)
                .stroke(Stroke::new(1.0_f32, p.border))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                .show(ui, |ui| {
                    ui.set_width(184.0);
                    ui.spacing_mut().interact_size.y = 16.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(crate::lucide::SEARCH)
                                .size(11.0)
                                .color(p.text_muted),
                        );
                        ui.add_enabled(
                            local_windows || self.systemd_deps_view_mode == 0,
                            egui::TextEdit::singleline(&mut self.systemd_deps_filter)
                                .font(egui::FontId::proportional(11.5))
                                .text_color(p.text_secondary)
                                .hint_text(
                                    RichText::new("Filter dependencies…").color(p.text_muted),
                                )
                                .frame(false)
                                .margin(egui::Vec2::ZERO)
                                .clip_text(true)
                                .desired_width(ui.available_width()),
                        );
                    });
                });

            if !local_windows {
                // View Mode segmented buttons
                    let btn_cat = egui::Button::new(RichText::new("Categorized").size(11.0).color(
                        if self.systemd_deps_view_mode == 0 {
                            p.accent_text
                    } else {
                        p.text_secondary
                    },
                ))
                .fill(if self.systemd_deps_view_mode == 0 {
                    p.accent
                } else {
                    p.bg_button
                })
                .rounding(Rounding::same(999.0));
                if ui.add(btn_cat).clicked() {
                    self.systemd_deps_view_mode = 0;
                }

                let btn_tree = egui::Button::new(RichText::new("Dependency Tree").size(11.0).color(
                    if self.systemd_deps_view_mode == 1 {
                        p.accent_text
                    } else {
                        p.text_secondary
                    },
                ))
                .fill(if self.systemd_deps_view_mode == 1 {
                    p.accent
                } else {
                    p.bg_button
                })
                .rounding(Rounding::same(999.0));
                if ui.add(btn_tree).clicked() {
                    self.systemd_deps_view_mode = 1;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let btn_ref = egui::Button::new(
                    RichText::new(format!("{} Refresh", crate::lucide::REFRESH_CW))
                        .size(11.0)
                        .color(p.text_secondary),
                )
                .fill(p.bg_button)
                .rounding(Rounding::same(999.0));
                if ui.add(btn_ref).hover_tip("Refresh dependencies").clicked() {
                    let cache_key = format!(
                        "{}:{}:{}",
                        host_opt.map(|h| h.id.as_str()).unwrap_or("local"),
                        s.name,
                        user_mode
                    );
                    if let Ok(mut c) = self.systemd_deps_cache.lock() {
                        c.remove(&cache_key);
                    }
                    self.trigger_systemd_unit_dependencies_fetch(&s.name, user_mode, host_opt);
                }
            });
        });

        ui.add_space(6.0);

        if is_deps_loading
            && deps.requires.is_empty()
            && deps.wants.is_empty()
            && deps.after.is_empty()
            && deps.tree_output.is_empty()
        {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if local_windows { "Loading service dependencies..." } else { "Resolving systemd dependency graph..." })
                        .size(12.0)
                        .color(p.text_muted),
                );
            });
            return;
        }

        if local_windows || self.systemd_deps_view_mode == 0 {
            // Categorized View
            ScrollArea::vertical()
                .id_salt("systemd_deps_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let filter = self.systemd_deps_filter.trim().to_lowercase();

                    let windows_categories = [
                        ("Depends on", "Services required by this service.", &deps.requires, p.danger),
                        ("Dependent services", "Services that require this service.", &deps.required_by, p.warning),
                    ];
                    let systemd_categories = [
                        ("Requires (Hard Dependencies)", "Units pulled in when this unit starts. Ordering is controlled separately by After and Before.", &deps.requires, p.danger),
                        ("Wants (Soft Dependencies)", "Suggested units that start alongside this unit. A failure does not stop this unit.", &deps.wants, p.info),
                        ("After (Order After)", "Orders this unit after these units when both are started; does not pull them in.", &deps.after, p.accent),
                        ("Before (Order Before)", "Orders this unit before these units when both are started; does not pull them in.", &deps.before, p.info),
                        ("Conflicts (Incompatible Units)", "Units that cannot run simultaneously with this unit.", &deps.conflicts, p.danger),
                        ("Required By (Reverse Hard Dependencies)", "Units on the system that strictly require this unit.", &deps.required_by, p.warning),
                        ("Wanted By (Reverse Soft Dependencies)", "Units on the system that declare Wants= on this unit.", &deps.wanted_by, p.success),
                        ("Part Of", "Stopping or restarting these units propagates to this unit.", &deps.part_of, p.accent),
                        ("Binds To", "Units whose disappearance also stops this unit.", &deps.binds_to, p.warning),
                    ];

                    let mut any_shown = false;
                    let categories: &[_] = if local_windows { &windows_categories } else { &systemd_categories };
                    for &(cat_title, cat_desc, cat_units, accent_color) in categories {
                        let filtered_units: Vec<&String> = cat_units.iter()
                            .filter(|u| filter.is_empty() || u.to_lowercase().contains(&filter))
                            .collect();

                        if filtered_units.is_empty() && !filter.is_empty() {
                            continue;
                        }
                        any_shown = true;

                        Frame::none()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0_f32, p.border.gamma_multiply(0.4)))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(format!("● {}", cat_title)).size(12.0).strong().color(accent_color));
                                    ui.label(RichText::new(format!("({})", filtered_units.len())).size(11.0).color(p.text_muted));
                                });
                                ui.label(RichText::new(cat_desc).size(10.5).color(p.text_muted));
                                ui.add_space(4.0);

                                if filtered_units.is_empty() {
                                    ui.label(RichText::new("None declared").size(10.5).italics().color(p.text_muted));
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                                        for unit_name in filtered_units {
                                            // Find unit status in services_list
                                            let s_status = services_list.iter().find(|s| s.name == **unit_name);
                                            let (dot, _dot_color) = if let Some(known) = s_status {
                                                if known.is_active() {
                                                    (crate::lucide::CHECK, p.success)
                                                } else if known.is_failed() {
                                                    (crate::lucide::X, p.danger)
                                                } else {
                                                    (crate::lucide::CIRCLE, p.text_muted)
                                                }
                                            } else if unit_name.ends_with(".target") {
                                                (crate::lucide::RADIO, Color32::from_rgb(148, 163, 184))
                                            } else if unit_name.ends_with(".socket") {
                                                (crate::lucide::NETWORK, p.info)
                                            } else if unit_name.ends_with(".slice") {
                                                (crate::lucide::LAYERS, p.accent)
                                            } else {
                                                (crate::lucide::SETTINGS, p.text_muted)
                                            };

                                            let btn = egui::Button::new(
                                                RichText::new(format!("{} {}", dot, unit_name))
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(p.text_primary),
                                            )
                                            .fill(p.bg_button)
                                            .stroke(Stroke::new(1.0_f32, p.border.gamma_multiply(0.4)))
                                            .rounding(Rounding::same(8.0)).wrap_mode(egui::TextWrapMode::Truncate);
                                            let width = ui.fonts(|fonts| fonts.layout_no_wrap(unit_name.to_string(), egui::FontId::monospace(11.0), p.text_primary).size().x + 28.0)
                                                .min(ui.max_rect().width()).min(280.0);
                                            if ui.add_sized([width, 24.0], btn).hover_tip(format!("Click to view and inspect dependencies for {}", unit_name)).clicked() {
                                                navigate_to_unit = Some((*unit_name).clone());
                                            }
                                        }
                                    });
                                }
                            });
                        ui.add_space(6.0);
                    }

                    if !any_shown {
                        ui.add_space(20.0);
                        ui.label(RichText::new("No matching dependencies found").size(12.0).color(p.text_muted));
                    }
                });
        } else {
            // Dependency Tree View
            let tree_h = (ui.available_height() - 16.0).max(0.0);
            Frame::none()
                .fill(p.terminal_bg)
                .stroke(Stroke::new(1.0_f32, p.border.gamma_multiply(0.6)))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    ui.set_height(tree_h);
                    ScrollArea::both()
                        .id_salt(("systemd_deps_tree_scroll", &s.name))
                        .max_height(tree_h).drag_to_scroll(false)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if deps.tree_output.trim().is_empty() {
                                ui.label(RichText::new("No dependency tree output returned from systemctl list-dependencies.").size(11.0).color(p.text_muted));
                            } else {
                                ui.add(egui::Label::new(RichText::new(&deps.tree_output)
                                    .size(11.5).monospace().color(p.log_stdout)).extend().selectable(true));
                            }
                        });
                });
        }

        if let Some(target_unit) = navigate_to_unit {
            self.systemd_deps_history.push(s.name.clone());
            self.select_systemd_unit(&target_unit, user_mode, host_opt);
        }
    }
}
