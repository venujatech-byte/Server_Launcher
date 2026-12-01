use super::*;

const PROCESS_ROW_GAP: f32 = 6.0;

// Reserve the space for offscreen cards in two batches. Unknown heights use
// the existing per-row measurement path until the section can be indexed.
fn process_row_window(
    ui: &Ui,
    rows: impl Iterator<Item = (egui::Id, ProcessRowLayout)>,
    len: usize,
) -> (std::ops::Range<usize>, f32, f32) {
    let spacing = ui.spacing().item_spacing.y;
    let offsets = ui.ctx().data(|data| {
        let mut offsets = Vec::with_capacity(len + 1);
        offsets.push(0.0);
        for (id, layout) in rows {
            let row = data.get_temp::<MeasuredProcessRow>(id)?;
            if row.layout != layout || !row.height.is_finite() || row.height <= 0.0 {
                return None;
            }
            offsets.push(offsets.last()? + row.height + spacing + PROCESS_ROW_GAP);
        }
        Some(offsets)
    });
    let Some(offsets) = offsets else {
        return (0..len, 0.0, 0.0);
    };

    let viewport = ui
        .clip_rect()
        .expand(80.0)
        .translate(-ui.cursor().min.to_vec2());
    let start = offsets[1..].partition_point(|&end| end < viewport.top());
    let end = offsets[..len].partition_point(|&start| start <= viewport.bottom());
    debug_assert!(start <= end && end <= len);
    (start..end, offsets[start], offsets[len] - offsets[end])
}

fn reserve_process_rows(ui: &mut Ui, height: f32) {
    if height > 0.0 {
        let size = egui::vec2(
            ui.available_width(),
            (height - ui.spacing().item_spacing.y).max(0.0),
        );
        ui.allocate_space(size);
    }
}

const LISTENER_ACTIONS_WIDTH: f32 = 176.0;
const LISTENER_COLUMN_GAP: f32 = 6.0;

fn listener_columns(metrics: bool) -> &'static [(&'static str, f32)] {
    if metrics {
        &[("PID", 52.0), ("PORT", 62.0), ("STATUS", 84.0), ("CPU", 54.0), ("RAM", 70.0)]
    } else {
        &[("PID", 52.0), ("PORT", 62.0), ("STATUS", 84.0)]
    }
}

fn listener_name_width(available: f32, metrics: bool) -> f32 {
    let columns = listener_columns(metrics);
    let reserved: f32 = columns.iter().map(|(_, width)| width).sum();
    (available - reserved - LISTENER_ACTIONS_WIDTH
        - LISTENER_COLUMN_GAP * (columns.len() + 1) as f32).max(0.0)
}

fn listener_label(ui: &mut Ui, width: f32, text: RichText) {
    ui.add_sized([width, 20.0], egui::Label::new(text).truncate().halign(egui::Align::Min));
}

fn listener_identity(ui: &mut Ui, width: f32, name: &str, subtitle: &str, system: bool, p: &crate::theme::ThemePalette) {
    ui.allocate_ui_with_layout(egui::vec2(width, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_width(width);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 8.0, p.bg_button);
        let icon = if system { crate::lucide::SERVER } else { crate::lucide::TERMINAL };
        let color = if system { p.text_muted } else { p.info };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(13.0), color);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(RichText::new(name).size(12.5).strong().color(p.text_primary)).truncate())
                .hover_tip(name);
            ui.add(egui::Label::new(RichText::new(subtitle).size(10.0).color(p.text_muted)).truncate());
        });
    });
}

fn listener_status(ui: &mut Ui, running: bool, p: &crate::theme::ThemePalette) {
    let (label, fill, color) = if running {
        ("Running", p.success_subtle, p.success)
    } else {
        ("Stopped", p.bg_button, p.text_muted)
    };
    Frame::none().fill(fill).rounding(Rounding::same(7.0))
        .inner_margin(egui::Margin::symmetric(7.0, 4.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.0, color);
                ui.label(RichText::new(label).size(10.5).color(color));
            });
        });
}

fn listener_expand(ui: &mut Ui, expanded: bool, p: &crate::theme::ThemePalette) -> bool {
    let (icon, tip) = if expanded {
        (crate::lucide::CHEVRON_DOWN, "Collapse process details")
    } else {
        (crate::lucide::CHEVRON_RIGHT, "Expand process details")
    };
    ui.add_sized([28.0, 26.0], egui::Button::new(RichText::new(icon).size(12.0).color(p.text_secondary))
        .fill(p.bg_button).stroke(Stroke::NONE).rounding(Rounding::same(7.0)))
        .hover_tip(tip).clicked()
}

impl LauncherApp {
    pub(in crate::app) fn render_inline_terminal(
        &mut self,
        ui: &mut egui::Ui,
        port: u16,
        _name: &str,
        pid: Option<u32>,
        cwd: &str,
    ) {
        let p = self.palette();
        Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(12.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
                    let pid_str = pid.map(|p| p.to_string()).unwrap_or_else(|| "unavailable".to_string());
                    let metadata = format!("Port :{} · PID {}", port, pid_str);
                    let mut heading = egui::text::LayoutJob::default();
                    heading.append(&format!("{} ", crate::lucide::TERMINAL), 0.0, egui::TextFormat {
                        font_id: egui::FontId::proportional(11.5), color: p.accent,
                        ..Default::default()
                    });
                    heading.append("Command Console", 0.0, egui::TextFormat {
                        font_id: egui::FontId::proportional(11.5), color: p.text_primary,
                        ..Default::default()
                    });
                    heading.append(&format!("  {}", metadata), 0.0, egui::TextFormat {
                        font_id: egui::FontId::proportional(10.5), color: p.text_muted,
                        ..Default::default()
                    });
                    let heading_width = (ui.available_width() - 162.0).max(0.0);
                    ui.allocate_ui_with_layout(egui::vec2(heading_width, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_width(heading_width);
                        ui.add(egui::Label::new(heading).truncate().halign(egui::Align::Min))
                            .hover_tip(format!("Command Console · {}", metadata));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Buttons use weak fills; set each state locally to follow the active palette.
                        let visuals = ui.visuals_mut();
                        visuals.override_text_color = None;
                        visuals.widgets.inactive.weak_bg_fill = p.bg_subtle;
                        visuals.widgets.hovered.weak_bg_fill = p.bg_button_hover;
                        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
                        visuals.widgets.active.weak_bg_fill = p.accent_subtle;
                        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.accent);
                        let button = |icon: &str, label: &str, width: f32| {
                            egui::Button::new(RichText::new(format!("{} {}", icon, label)).size(10.5))
                                .rounding(Rounding::same(6.0)).min_size(egui::vec2(width, 24.0))
                        };
                        if ui.add(button(crate::lucide::REFRESH_CW, "Refresh Logs", 92.0)).hover_tip("Load available process logs; commands run separately from the server process").clicked() {
                            self.refresh_inline_logs(port, pid, cwd);
                        }
                        if ui.add(button(crate::lucide::TRASH, "Clear", 58.0)).hover_tip("Clear terminal output").clicked() {
                            self.clear_inline_logs(port);
                        }
                    });
                });
                let directory = if cwd.is_empty() { "launcher working directory" } else { cwd };
                ui.add(egui::Label::new(RichText::new(format!("Commands in: {}", directory))
                    .size(10.5).color(p.text_muted)).truncate())
                    .hover_tip(format!("Working directory: {}\nEach command starts a separate shell; it does not send input to the server process.\nRefresh Logs loads available process logs on demand.", directory));
                ui.add_space(4.0);

                let logs = self.inline_terminal_sessions.get(&port).and_then(|session| session.logs.lock().ok());
                render_inline_console_output(ui, port, logs.as_deref(), &p);
                drop(logs);

                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new(">").size(11.5).monospace().strong().color(p.accent));
                    let input_width = (ui.available_width() - 32.0 - 58.0 - 2.0 * ui.spacing().item_spacing.x).max(0.0);
                    let input_ref = self.inline_terminal_inputs.entry(port).or_default();
                    let resp = ui.add_sized([input_width, 24.0],
                        egui::TextEdit::singleline(input_ref)
                            .hint_text("Enter command…")
                            .desired_width(input_width)
                            .font(egui::FontId::monospace(11.5))
                            .margin(egui::vec2(8.0, 4.0)),
                    );
                    ui.add_sized([32.0, 24.0], egui::Label::new(RichText::new("Enter").size(10.0).color(p.text_muted)))
                        .hover_tip("Press Enter to run the command");
                    let run = egui::Button::new(RichText::new(format!("{} Run", crate::lucide::PLAY_FILLED))
                        .size(10.5).strong().color(p.accent_text))
                        .fill(p.accent).rounding(Rounding::same(6.0)).min_size(egui::vec2(58.0, 24.0));
                    let run_clicked = ui.add_enabled(!input_ref.trim().is_empty(), run)
                        .hover_tip("Run command · Enter").clicked();
                    let enter_pressed = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (enter_pressed || run_clicked) && !input_ref.trim().is_empty() {
                        let cmd = input_ref.trim().to_string();
                        input_ref.clear();
                        self.run_inline_command(port, &cmd, cwd);
                        resp.request_focus();
                    }
                });
            });
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Right Panel Tab 0: "Server Overview" (Fills available height)
    // ─────────────────────────────────────────────────────────────────────────
    pub(in crate::app) fn render_overview_content(&mut self, ui: &mut Ui) {
        let restart_error = ui.ctx().data_mut(|data| {
            let id = egui::Id::new("listener_restart_error");
            let error = data.get_temp::<String>(id);
            data.remove::<String>(id);
            error
        });
        if let Some(error) = restart_error {
            self.import_status_msg = Some((error, true, Instant::now()));
        }
        let p = self.palette();
        // Separate status from controls so the search field never competes with the heading.
        let is_scanning = self
            .scanner
            .is_scanning
            .lock()
            .map(|value| *value)
            .unwrap_or(false);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Local Processes")
                    .size(19.0)
                    .strong()
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if is_scanning {
                    ui.label(RichText::new("Scanning…").size(11.5).color(p.text_muted));
                    ui.spinner();
                } else {
                    ui.label(
                        RichText::new(format!("Last scan {}", self.scanner.get_last_scan_time()))
                            .size(11.5)
                            .color(p.text_muted),
                    );
                }
                ui.add_space(10.0);
                ui.label(RichText::new("Show CPU & RAM usage").size(11.5).color(p.text_secondary));
                let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 16.0), egui::Sense::click());
                if response.clicked() {
                    self.show_other_process_metrics = !self.show_other_process_metrics;
                }
                let enabled = self.show_other_process_metrics;
                response.widget_info(|| egui::WidgetInfo::selected(
                    egui::WidgetType::Checkbox, true, enabled, "Show CPU & RAM usage",
                ));
                ui.painter().rect_filled(rect, 99.0, if enabled { p.accent } else { p.bg_button });
                let x = if enabled { rect.right() - 8.0 } else { rect.left() + 8.0 };
                ui.painter().circle_filled(egui::pos2(x, rect.center().y), 5.0,
                    if enabled { p.accent_text } else { p.text_secondary });
                if response.has_focus() {
                    ui.painter().rect_stroke(rect.expand(2.0), 99.0, Stroke::new(1.0_f32, p.accent));
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let search_width =
                (ui.available_width() - 96.0 - ui.spacing().item_spacing.x).max(60.0);
            Frame::none()
                .fill(p.bg_button)
                .stroke(Stroke::new(1.0_f32, p.border))
                .rounding(Rounding::same(6.0))
                .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                .show(ui, |ui| {
                    ui.set_width((search_width - 20.0).max(40.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(crate::lucide::SEARCH)
                                .size(12.0)
                                .color(p.text_muted),
                        );
                        let clear_width = if self.overview_search_query.is_empty() {
                            0.0
                        } else {
                            24.0 + ui.spacing().item_spacing.x
                        };
                        let input_width = (ui.available_width() - clear_width).max(24.0);
                        let response = ui
                            .add_sized(
                                [input_width, 20.0],
                                egui::TextEdit::singleline(&mut self.overview_search_query)
                                    .font(egui::FontId::proportional(13.0))
                                    .hint_text(
                                        RichText::new("Search processes, ports or commands")
                                            .color(p.text_muted),
                                    )
                                    .desired_width(input_width)
                                    .frame(false),
                            )
                            .hover_tip("Search by process name, port or command · Ctrl+F");
                        if self.focus_overview_search {
                            response.request_focus();
                            self.focus_overview_search = false;
                            self.refresh_server_list();
                        }
                        if response.changed()
                            || (response.lost_focus()
                                && ui.input(|input| input.key_pressed(Key::Enter)))
                        {
                            self.refresh_server_list();
                        }
                        if !self.overview_search_query.is_empty()
                            && ui
                                .add_sized(
                                    [24.0, 20.0],
                                    egui::Button::new(RichText::new(crate::lucide::X).size(12.0))
                                        .frame(false),
                                )
                                .hover_tip("Clear search")
                                .clicked()
                        {
                            self.overview_search_query.clear();
                            self.refresh_server_list();
                        }
                    });
                });
            let refresh_label = if is_scanning {
                "Scanning…"
            } else {
                "Refresh"
            };
            if ui
                .add_enabled(
                    !is_scanning,
                    egui::Button::new(
                        RichText::new(format!("{} {refresh_label}", crate::lucide::REFRESH_CW))
                            .size(12.0)
                            .color(p.accent),
                    )
                    .fill(p.bg_button)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(6.0))
                    .min_size(egui::vec2(96.0, 28.0)),
                )
                .hover_tip("Scan for listening processes")
                .clicked()
            {
                self.refresh_server_list();
            }
        });

        ui.add_space(6.0);

        let q = self.overview_search_query.trim().to_lowercase();

        let listeners = self.scanner.get_listeners();
        let managed_pids: BTreeSet<u32> = self.services.iter()
            .filter(|service| service.is_active()).filter_map(|service| service.pid).collect();
        let managed_ports: BTreeSet<u16> = self
            .services
            .iter()
            .filter(|service| service.is_active())
            .map(|s| s.config.port)
            .filter(|&p| p > 0)
            .collect();

        let mut to_kill_pid = None;
        let mut to_restart_pid = None;
        let mut to_start_stopped: Option<(u16, String, String)> = None;
        let mut to_remove_stopped: Option<u16> = None;
        let mut to_launch_external_terminal: Option<(String, Option<u32>, u16, String, String)> = None;

        let unmanaged_raw: Vec<_> = listeners
            .iter()
            .filter(|listener| !listener_is_managed(listener, &managed_pids, &self.sys))
            .collect();

        let unmanaged_listeners: Vec<_> = if q.is_empty() {
            unmanaged_raw
        } else {
            unmanaged_raw
                .into_iter()
                .filter(|l| {
                    if l.name.to_lowercase().contains(&q)
                        || l.port.to_string().contains(&q)
                        || l.proto.to_lowercase().contains(&q)
                        || l.pid.map(|p| p.to_string().contains(&q)).unwrap_or(false)
                    {
                        return true;
                    }
                    if let Some(pid) = l.pid {
                        let (cmd, _) = self.get_proc_cmd_and_cwd(pid);
                        if let Some(c) = cmd {
                            if c.to_lowercase().contains(&q) {
                                return true;
                            }
                        }
                    }
                    false
                })
                .collect()
        };

        let running_ports: BTreeSet<u16> = listeners.iter().map(|l| l.port).collect();

        let visible_stopped: Vec<_> = self
            .stopped_external
            .iter()
            .filter(|(&port, (name, cmd, _))| {
                if running_ports.contains(&port) || managed_ports.contains(&port) {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                name.to_lowercase().contains(&q)
                    || port.to_string().contains(&q)
                    || cmd.to_lowercase().contains(&q)
            })
            .map(|(&port, (name, cmd, cwd))| (port, name.clone(), cmd.clone(), cwd.clone()))
            .collect();

        let metrics_on = self.show_other_process_metrics;
        let table_width = ui.available_width() - 24.0;
        let wide = listener_name_width(table_width, metrics_on) >= 115.0;
        if wide && (!unmanaged_listeners.is_empty() || !visible_stopped.is_empty()) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = LISTENER_COLUMN_GAP;
                ui.add_space(12.0 - LISTENER_COLUMN_GAP);
                let title = |text| RichText::new(text).size(9.5).strong().color(p.text_muted);
                listener_label(ui, listener_name_width(table_width, metrics_on), title("PROCESS"));
                for &(label, width) in listener_columns(metrics_on) {
                    listener_label(ui, width, title(label));
                }
                listener_label(ui, LISTENER_ACTIONS_WIDTH, title("ACTIONS"));
            });
        }

        // Keep the scrolling rows aligned with the fixed header.
        let floating_scrollbar = ui.spacing().scroll.floating;
        ui.spacing_mut().scroll.floating = true;
        ScrollArea::vertical()
            .id_salt("overview_scroll_body")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if unmanaged_listeners.is_empty() && visible_stopped.is_empty() {
                    Frame::none()
                        .fill(p.bg_card)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                        .show(ui, |ui| {
                            let msg = if q.is_empty() {
                                "No listening processes to show.".to_string()
                            } else {
                                format!("No processes matching \"{}\"", q)
                            };
                            ui.label(
                                RichText::new(msg)
                                    .size(12.5)
                                    .color(p.text_muted),
                            );
                        });
                } else {
                    let scale = ui.ctx().pixels_per_point().to_bits();
                    let running_row = |ui: &Ui, app: &Self, listener: &crate::scanner::ListenerInfo| {
                        let metrics = if app.show_other_process_metrics {
                            listener.pid.map(|pid| {
                                let (cpu, mem) = app.other_metrics.get(&pid).copied().unwrap_or((0.0, 0.0));
                                (cpu.to_bits(), mem.to_bits())
                            })
                        } else { None };
                        let row_layout = ProcessRowLayout {
                            width: ui.available_width().to_bits(), scale,
                            expanded: app.expanded_listeners.contains(&listener.port),
                            console: app.open_inline_terminals.contains(&listener.port), metrics,
                        };
                        let height_id = ui.make_persistent_id(("listener_measured_height", &listener.proto, listener.port, listener.pid));
                        (height_id, row_layout)
                    };
                    let (running, before, after) = process_row_window(
                        ui, unmanaged_listeners.iter().map(|listener| running_row(ui, self, listener)),
                        unmanaged_listeners.len(),
                    );
                    reserve_process_rows(ui, before);
                    for listener in &unmanaged_listeners[running] {
                        let (height_id, row_layout) = running_row(ui, self, listener);
                        if skip_measured_process_row(ui, height_id, row_layout) {
                            ui.add_space(PROCESS_ROW_GAP);
                            continue;
                        }
                        let (cmd_opt, cwd_opt) = listener.pid
                            .map(|p| self.get_proc_cmd_and_cwd(p))
                            .unwrap_or((None, None));
                        let cmd_str = cmd_opt.unwrap_or_default();
                        let cwd_str = cwd_opt.unwrap_or_default();

                        let row = ui.push_id(("external_process_card", &listener.proto, listener.port, listener.pid), |ui| Frame::none()
                            .fill(p.bg_card)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(12.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    let is_expanded = self.expanded_listeners.contains(&listener.port);
                                    let system = listener.name == "system/other";
                                    let subtitle = if system { "System process".to_owned() } else { format!("{} listener", listener.proto) };
                                    let pid = listener.pid.map_or_else(|| "—".to_owned(), |pid| pid.to_string());
                                    let port = format!(":{}", listener.port);
                                    let metrics = listener.pid.and_then(|pid| self.other_metrics.get(&pid)).copied();
                                    let cpu = metrics.map_or_else(|| "—".to_owned(), |(cpu, _)| format!("{cpu:.1}%"));
                                    let ram = metrics.map_or_else(|| "—".to_owned(), |(_, mem)| format!("{mem:.1} MB"));
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = LISTENER_COLUMN_GAP;
                                        let width = table_width;
                                        let name_width = if wide {
                                            listener_name_width(width, metrics_on)
                                        } else {
                                            (width - LISTENER_ACTIONS_WIDTH - LISTENER_COLUMN_GAP).max(36.0)
                                        };
                                        listener_identity(ui, name_width, &listener.name, &subtitle, system, &p);
                                        if wide {
                                            listener_label(ui, 52.0, RichText::new(&pid).size(10.5).monospace().color(p.text_secondary));
                                            listener_label(ui, 62.0, RichText::new(&port).size(10.5).monospace().color(p.info));
                                            ui.allocate_ui_with_layout(egui::vec2(84.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                ui.set_min_width(84.0);
                                                listener_status(ui, true, &p);
                                            });
                                            if metrics_on {
                                                listener_label(ui, 54.0, RichText::new(&cpu).size(10.5).color(p.info));
                                                listener_label(ui, 70.0, RichText::new(&ram).size(10.5).color(p.text_secondary));
                                            }
                                        }
                                        let identified = listener.pid.is_some() && listener.start_marker.is_some();
                                        let can_restart = identified && cfg!(target_os = "linux") && !cmd_str.is_empty();
                                        let restart = egui::Button::new(RichText::new(format!("{} Restart", crate::lucide::REFRESH_CW)).size(10.5)
                                            .color(if can_restart { p.info } else { p.text_muted }))
                                            .fill(if can_restart { p.info_subtle } else { p.bg_button })
                                            .stroke(Stroke::NONE).rounding(Rounding::same(7.0)).min_size(egui::vec2(76.0, 26.0));
                                        if ui.add_enabled(can_restart, restart).hover_tip("Restart this process")
                                            .disabled_hover_tip("Restart requires a verified process and its launch command.").clicked() {
                                            to_restart_pid = Some((*listener).clone());
                                        }
                                        let stop = egui::Button::new(RichText::new(format!("{} Stop", crate::lucide::STOP_FILLED)).size(10.5)
                                            .color(if identified { Color32::WHITE } else { p.danger }))
                                            .fill(if identified { p.danger } else { p.danger_subtle })
                                            .stroke(Stroke::NONE).rounding(Rounding::same(7.0)).min_size(egui::vec2(60.0, 26.0));
                                        if ui.add_enabled(identified, stop).hover_tip("Stop this process")
                                            .disabled_hover_tip("The scanner could not verify the process identity.").clicked() {
                                            to_kill_pid = Some((*listener).clone());
                                        }
                                        if listener_expand(ui, is_expanded, &p) {
                                            if is_expanded { self.expanded_listeners.remove(&listener.port); }
                                            else { self.expanded_listeners.insert(listener.port); }
                                        }
                                    });
                                    if !wide {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(format!("PID {pid}")).size(10.5).monospace().color(p.text_muted));
                                            ui.label(RichText::new(port).size(10.5).monospace().color(p.info));
                                            listener_status(ui, true, &p);
                                            if metrics_on {
                                                ui.label(RichText::new(format!("CPU {cpu}  ·  RAM {ram}")).size(10.5).color(p.text_secondary));
                                            }
                                        });
                                    }

                                    // Expandable location & command details
                                    if is_expanded {
                                        ui.add_space(8.0);
                                        Frame::none()
                                            .fill(p.bg_subtle)
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .rounding(Rounding::same(8.0))
                                            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    ui.set_width(ui.available_width());
                                                    if !cwd_str.is_empty() {
                                                        ui.horizontal(|ui| {
                                                            ui.label(RichText::new(format!("{} Location:", crate::lucide::FOLDER)).size(11.0).strong().color(p.accent));
                                                            process_detail_value(ui, &cwd_str, p.text_primary);
                                                        });
                                                    }
                                                    if !cmd_str.is_empty() {
                                                        if !cwd_str.is_empty() {
                                                            ui.add_space(4.0);
                                                        }
                                                        ui.horizontal(|ui| {
                                                            ui.label(RichText::new(format!("{} Command:", crate::lucide::SETTINGS)).size(11.0).strong().color(p.accent));
                                                            process_detail_value(ui, &cmd_str, p.text_secondary);
                                                        });
                                                    }
                                                    if cwd_str.is_empty() && cmd_str.is_empty() {
                                                        ui.label(
                                                            RichText::new("Working directory and command line are unavailable.")
                                                                .size(10.5)
                                                                .color(p.text_secondary),
                                                        );
                                                    }

                                                    ui.add_space(8.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        if !self.open_inline_terminals.contains(&listener.port) {
                                                            let btn_inline = egui::Button::new(
                                                                RichText::new(format!("{} Open Console", crate::lucide::TERMINAL))
                                                                    .size(11.0).strong().color(p.accent),
                                                            )
                                                            .fill(p.bg_button)
                                                            .stroke(Stroke::NONE)
                                                            .rounding(Rounding::same(999.0));
                                                            if ui.add(btn_inline).hover_tip("Open a shell-command console and load available process logs").clicked() {
                                                                self.open_inline_terminals.insert(listener.port);
                                                                self.ensure_inline_session(listener.port, &listener.name, listener.pid, &cmd_str, &cwd_str);
                                                            }
                                                        }

                                                        let btn_external = egui::Button::new(
                                                            RichText::new(format!("{} External Terminal", crate::lucide::EXTERNAL_LINK))
                                                                .size(11.0)
                                                                .strong()
                                                                .color(p.info),
                                                        )
                                                        .fill(p.bg_button)
                                                        .stroke(Stroke::NONE)
                                                        .rounding(Rounding::same(999.0));

                                                        if ui.add(btn_external).hover_tip("Open desktop terminal window (gnome-terminal, alacritty, etc.) in working directory").clicked() {
                                                            to_launch_external_terminal = Some((
                                                                listener.name.clone(),
                                                                listener.pid,
                                                                listener.port,
                                                                cmd_str.clone(),
                                                                cwd_str.clone(),
                                                            ));
                                                        }

                                                        if self.open_inline_terminals.contains(&listener.port) {
                                                            let close = egui::Button::new(
                                                                RichText::new(format!("{} Close Console", crate::lucide::X))
                                                                    .size(11.0).color(p.text_secondary),
                                                            )
                                                            .fill(p.bg_button)
                                                            .stroke(Stroke::NONE)
                                                            .rounding(Rounding::same(999.0));
                                                            if ui.add(close).clicked() {
                                                                self.open_inline_terminals.remove(&listener.port);
                                                            }
                                                        }

                                                        if !cwd_str.is_empty() {
                                                            let btn_folder = egui::Button::new(
                                                                RichText::new(format!("{} Open Folder", crate::lucide::FOLDER))
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(p.warning),
                                                            )
                                                            .fill(p.bg_button)
                                                            .stroke(Stroke::NONE)
                                                            .rounding(Rounding::same(999.0));

                                                            if ui.add(btn_folder).hover_tip("Open working directory in desktop file manager (xdg-open)").clicked() {
                                                                crate::service::open_folder(&cwd_str);
                                                            }

                                                            let btn_vscode = egui::Button::new(
                                                                RichText::new(format!("{} VS Code", crate::lucide::CODE))
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(p.info),
                                                            )
                                                            .fill(p.bg_button)
                                                            .stroke(Stroke::NONE)
                                                            .rounding(Rounding::same(999.0));

                                                            if ui.add(btn_vscode).hover_tip("Open working directory in VS Code (code .)").clicked() {
                                                                crate::service::open_in_vscode(&cwd_str);
                                                            }
                                                        }
                                                    });

                                                    if self.open_inline_terminals.contains(&listener.port) {
                                                        ui.add_space(8.0);
                                                        self.render_inline_terminal(ui, listener.port, &listener.name, listener.pid, &cwd_str);
                                                    }
                                                });
                                            });
                                    }
                                });
                            }));

                        ui.ctx().data_mut(|data| data.insert_temp(height_id, MeasuredProcessRow {
                            layout: row_layout, height: row.response.rect.height(),
                        }));
                        ui.add_space(PROCESS_ROW_GAP);
                    }

                    reserve_process_rows(ui, after);

                    let stopped_row = |ui: &Ui, app: &Self, port: &u16| {
                        let row_layout = ProcessRowLayout {
                            width: ui.available_width().to_bits(), scale,
                            expanded: app.expanded_listeners.contains(port),
                            console: app.open_inline_terminals.contains(port), metrics: None,
                        };
                        let height_id = ui.make_persistent_id(("stopped_measured_height", *port));
                        (height_id, row_layout)
                    };
                    let (stopped, before, after) = process_row_window(
                        ui, visible_stopped.iter().map(|(port, ..)| stopped_row(ui, self, port)),
                        visible_stopped.len(),
                    );
                    reserve_process_rows(ui, before);
                    for (port, name, cmd, cwd) in &visible_stopped[stopped] {
                        let (height_id, row_layout) = stopped_row(ui, self, port);
                        if skip_measured_process_row(ui, height_id, row_layout) {
                            ui.add_space(PROCESS_ROW_GAP);
                            continue;
                        }
                        let row = ui.push_id(("stopped_process_card", *port), |ui| Frame::none()
                            .fill(p.bg_card)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(12.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    let is_expanded = self.expanded_listeners.contains(port);
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let actions_width = 76.0 + 24.0 + 2.0 * ui.spacing().item_spacing.x;
                                        let identity_width = (ui.available_width() - actions_width).max(0.0);
                                        ui.allocate_ui_with_layout(egui::vec2(identity_width, 24.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                            ui.set_width(identity_width);
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                draw_status_dot(ui, p.text_muted);
                                                let icon = if is_expanded { crate::lucide::CHEVRON_DOWN } else { crate::lucide::CHEVRON_RIGHT };
                                                let toggle = egui::Button::new(RichText::new(icon).size(11.0).color(p.text_secondary))
                                                    .fill(p.bg_button).rounding(Rounding::same(6.0)).min_size(egui::vec2(22.0, 24.0));
                                                if ui.add(toggle).hover_tip(if is_expanded { "Collapse process details" } else { "Expand process details" }).clicked() {
                                                    if is_expanded { self.expanded_listeners.remove(port); }
                                                    else { self.expanded_listeners.insert(*port); }
                                                }
                                                ui.add(egui::Label::new(RichText::new(name).size(12.5).strong().color(p.text_primary)).truncate()).hover_tip(name);
                                            });
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing.x = 8.0;
                                                ui.label(RichText::new(format!(":{}", port)).size(10.5).monospace().color(p.info));
                                                ui.label(RichText::new("Stopped").size(10.5).color(p.text_muted));
                                            });
                                        });
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                            let remove = egui::Button::new(RichText::new(crate::lucide::X).size(11.0).color(p.text_secondary))
                                                .fill(p.bg_button).rounding(Rounding::same(6.0)).min_size(egui::vec2(24.0, 24.0));
                                            if ui.add(remove).hover_tip("Remove stopped process from this list").clicked() { to_remove_stopped = Some(*port); }
                                            let start = egui::Button::new(RichText::new(format!("{} Start", crate::lucide::PLAY_FILLED)).size(10.5).color(p.accent_text))
                                                .fill(p.accent).rounding(Rounding::same(6.0)).min_size(egui::vec2(76.0, 24.0));
                                            if ui.add(start).hover_tip("Start this process").clicked() { to_start_stopped = Some((*port, cmd.clone(), cwd.clone())); }
                                        });
                                    });

                                    // Expandable location & command details for stopped
                                    if is_expanded {
                                        ui.add_space(8.0);
                                        Frame::none()
                                            .fill(p.bg_subtle)
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .rounding(Rounding::same(8.0))
                                            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    ui.set_width(ui.available_width());
                                                    if !cwd.is_empty() {
                                                        ui.horizontal(|ui| {
                                                            ui.label(RichText::new(format!("{} Location:", crate::lucide::FOLDER)).size(11.0).strong().color(p.accent));
                                                            process_detail_value(ui, cwd, p.text_primary);
                                                        });
                                                    }
                                                    if !cmd.is_empty() {
                                                        if !cwd.is_empty() {
                                                            ui.add_space(4.0);
                                                        }
                                                        ui.horizontal(|ui| {
                                                            ui.label(RichText::new(format!("{} Command:", crate::lucide::SETTINGS)).size(11.0).strong().color(p.accent));
                                                            process_detail_value(ui, cmd, p.text_secondary);
                                                        });
                                                    }
                                                    if cwd.is_empty() && cmd.is_empty() {
                                                        ui.label(
                                                            RichText::new("No command line or location saved.")
                                                                .size(10.5)
                                                                .italics()
                                                                .color(p.text_muted),
                                                        );
                                                    }

                                                    ui.add_space(8.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        if !self.open_inline_terminals.contains(port) {
                                                            let btn_inline = egui::Button::new(
                                                                RichText::new(format!("{} Open Console", crate::lucide::TERMINAL))
                                                                    .size(11.0).strong().color(p.accent),
                                                            )
                                                            .fill(p.bg_button)
                                                            .stroke(Stroke::NONE)
                                                            .rounding(Rounding::same(999.0));
                                                            if ui.add(btn_inline).hover_tip("Open a shell-command console in this working directory").clicked() {
                                                                self.open_inline_terminals.insert(*port);
                                                                self.ensure_inline_session(*port, name, None, cmd, cwd);
                                                            }
                                                        }

                                                        let btn_external = egui::Button::new(
                                                            RichText::new(format!("{} External Terminal", crate::lucide::EXTERNAL_LINK))
                                                                .size(11.0)
                                                                .strong()
                                                                .color(p.info),
                                                        )
                                                        .fill(p.bg_button)
                                                        .stroke(Stroke::NONE)
                                                        .rounding(Rounding::same(999.0));

                                                        if ui.add(btn_external).hover_tip("Open desktop terminal window (gnome-terminal, alacritty, etc.) in working directory").clicked() {
                                                            to_launch_external_terminal = Some((
                                                                name.clone(),
                                                                None,
                                                                *port,
                                                                cmd.clone(),
                                                                cwd.clone(),
                                                            ));
                                                        }

                                                        if self.open_inline_terminals.contains(port) {
                                                            let close = egui::Button::new(
                                                                RichText::new(format!("{} Close Console", crate::lucide::X))
                                                                    .size(11.0).color(p.text_secondary),
                                                            )
                                                            .fill(p.bg_button)
                                                            .stroke(Stroke::NONE)
                                                            .rounding(Rounding::same(999.0));
                                                            if ui.add(close).clicked() {
                                                                self.open_inline_terminals.remove(port);
                                                            }
                                                        }

                                                        if !cwd.is_empty() {
                                                            let btn_folder = egui::Button::new(
                                                                RichText::new(format!("{} Open Folder", crate::lucide::FOLDER))
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(p.warning),
                                                            )
                                                            .fill(p.bg_button)
                                                            .stroke(Stroke::NONE)
                                                            .rounding(Rounding::same(999.0));

                                                            if ui.add(btn_folder).hover_tip("Open working directory in desktop file manager (xdg-open)").clicked() {
                                                                crate::service::open_folder(cwd);
                                                            }

                                                            let btn_vscode = egui::Button::new(
                                                                RichText::new(format!("{} VS Code", crate::lucide::CODE))
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(p.info),
                                                            )
                                                            .fill(p.bg_button)
                                                            .stroke(Stroke::NONE)
                                                            .rounding(Rounding::same(999.0));

                                                            if ui.add(btn_vscode).hover_tip("Open working directory in VS Code (code .)").clicked() {
                                                                crate::service::open_in_vscode(cwd);
                                                            }
                                                        }
                                                    });

                                                    if self.open_inline_terminals.contains(port) {
                                                        ui.add_space(8.0);
                                                        self.render_inline_terminal(ui, *port, name, None, cwd);
                                                    }
                                                });
                                            });
                                    }
                                });
                            }));

                        ui.ctx().data_mut(|data| data.insert_temp(height_id, MeasuredProcessRow {
                            layout: row_layout, height: row.response.rect.height(),
                        }));
                        ui.add_space(PROCESS_ROW_GAP);
                    }
                    reserve_process_rows(ui, after);
                }

                if let Some((name, pid, port, cmd, cwd)) = to_launch_external_terminal {
                    crate::service::open_in_console(&name, pid, port, &cwd, &cmd);
                }

                if let Some(listener) = to_kill_pid {
                    let launch = crate::scanner::listener_launch(&listener);
                    match crate::scanner::stop_listener(&listener) {
                        Ok(()) => {
                            if let Some((cmd, cwd)) = launch {
                                self.stopped_external.insert(listener.port, (listener.name, cmd, cwd));
                            }
                        }
                        Err(error) => self.import_status_msg = Some((error, true, Instant::now())),
                    }
                    self.scanner.trigger_scan();
                }

                if let Some(listener) = to_restart_pid {
                    if let Some((cmd, cwd)) = crate::scanner::listener_launch(&listener) {
                        if let Err(error) = crate::scanner::stop_listener(&listener) {
                            self.import_status_msg = Some((error, true, Instant::now()));
                        } else if let Some(pid) = listener.pid {
                            let scanner = self.scanner.clone();
                            let ctx = ui.ctx().clone();
                            std::thread::spawn(move || {
                                let deadline = Instant::now() + std::time::Duration::from_secs(2);
                                while crate::scanner::listener_process_start(pid) == listener.start_marker
                                    && Instant::now() < deadline
                                {
                                    std::thread::sleep(std::time::Duration::from_millis(50));
                                }
                                let result = if crate::scanner::listener_process_start(pid) != listener.start_marker
                                    && !crate::scanner::scan_system_listening_ports().iter().any(|entry| entry.port == listener.port)
                                {
                                    std::process::Command::new("sh").args(["-c", &cmd]).current_dir(&cwd)
                                        .spawn().map(|_| ()).map_err(|error| format!("Restart failed: {error}"))
                                } else {
                                    Err("Restart canceled because the original process or port is still active.".into())
                                };
                                if let Err(error) = result {
                                    ctx.data_mut(|data| data.insert_temp(egui::Id::new("listener_restart_error"), error));
                                }
                                scanner.trigger_scan();
                                ctx.request_repaint();
                            });
                        }
                    } else {
                        self.import_status_msg = Some(("Could not verify the process launch details.".into(), true, Instant::now()));
                        self.scanner.trigger_scan();
                    }
                }

                if let Some((port, cmd, cwd)) = to_start_stopped {
                    self.stopped_external.remove(&port);
                    if !cmd.is_empty() {
                        let cmd_to_run = cmd.clone();
                        let cwd_to_run = cwd.clone();
                        std::thread::spawn(move || {
                            #[cfg(target_os = "windows")]
                            let _ = std::process::Command::new("cmd.exe")
                                .args(&["/C", &cmd_to_run])
                                .current_dir(&cwd_to_run)
                                .spawn();
                            #[cfg(not(target_os = "windows"))]
                            let _ = std::process::Command::new("sh")
                                .args(&["-c", &cmd_to_run])
                                .current_dir(&cwd_to_run)
                                .spawn();
                        });
                    }
                    self.scanner.trigger_scan();
                }

                if let Some(port) = to_remove_stopped {
                    self.stopped_external.remove(&port);
                }
            });
        ui.spacing_mut().scroll.floating = floating_scrollbar;
    }
}
