fn show_service_history(
    ui: &mut egui::Ui,
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    report: &super::setup::model::ServiceInventoryReport,
    history: Option<&Result<Vec<super::setup::history::HistoryRecord>, String>>,
    allow_undo: bool,
    palette: &crate::theme::ThemePalette,
) -> Option<super::setup::history::HistoryRecord> {
    let records = match history {
        Some(Ok(records)) => records
            .iter()
            .filter(|record| record.protocol == protocol.label())
            .collect::<Vec<_>>(),
        Some(Err(error)) => {
            egui::Frame::none()
                .fill(tier_fill(palette, 2))
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::NONE)
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("Recent service changes")
                            .size(14.0)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add_space(8.0);
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("History unavailable: {error}"),
                    );
                });
            return None;
        }
        None => return None,
    };
    if records.is_empty() {
        egui::Frame::none()
            .fill(tier_fill(palette, 2))
            .rounding(Rounding::same(12.0))
            .stroke(Stroke::NONE)
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("Recent service changes")
                        .size(14.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(8.0);
                ui.label("No service changes recorded yet.");
            });
        return None;
    }

    let mut requested_undo = None;
    egui::Frame::none()
        .fill(tier_fill(palette, 2))
        .rounding(Rounding::same(12.0))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Recent service changes")
                    .size(14.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(8.0);
            for (index, record) in records.iter().enumerate() {
                egui::Frame::none()
                    .fill(tier_fill(palette, 3))
                    .rounding(Rounding::same(10.0))
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.set_width(ui.available_width());
                            ui.strong(&record.action);
                            let timestamp = format_history_timestamp(&record.at);
                            let response = ui.label(
                                egui::RichText::new(timestamp)
                                    .small()
                                    .color(palette.text_muted),
                            );
                            response.on_hover_text(&record.at);
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                            if let Some(distro) = &record.distro {
                                ui.weak(distro);
                            }
                            ui.weak(if record.completed { "Complete" } else { "Partial" });
                            if let Some(installed) = record.verified_server_installed {
                                ui.weak(if installed {
                                    "Scan confirmed server installed"
                                } else {
                                    "Scan confirmed server removed"
                                });
                            }
                            ui.weak(format!("{} step(s)", record.completed_steps.len()));
                            if index == 0 && protocol == DesktopProtocol::Rdp {
                                let service = report.service(protocol);
                                let reason = if !allow_undo {
                                    Some("Wait for the current action to finish.")
                                } else if report.init_system != Some(super::setup::model::InitSystem::Systemd)
                                    || service.unit_present != Some(true)
                                {
                                    Some("Undo needs a known prior state and current systemd status.")
                                } else {
                                    super::setup::plan::build_restore_plan(
                                        report,
                                        record.prior_unit_active,
                                        record.prior_unit_enabled,
                                        service.unit_active,
                                        service.unit_enabled,
                                        service.configured_loopback,
                                    )
                                    .err()
                                };
                                let response = ui.add_enabled(
                                    reason.is_none(),
                                    egui::Button::new("Undo").min_size(egui::vec2(54.0, 24.0)),
                                );
                                if let Some(reason) = reason {
                                    response.on_disabled_hover_text(reason);
                                } else if response.clicked() {
                                    requested_undo = Some((**record).clone());
                                }
                            }
                        });
                    });
                ui.add_space(8.0);
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "History for {} · {}@{}:{}",
                        host.name, host.user, host.host, host.port
                    ))
                    .small()
                    .color(palette.text_muted),
                )
                .wrap(),
            );
        });
    requested_undo
}

fn show_service_scan_placeholder(ui: &mut egui::Ui, protocol: DesktopProtocol) {
    let service_name = match protocol {
        DesktopProtocol::Rdp => "xrdp",
        DesktopProtocol::Vnc => "TigerVNC",
    };
    egui::Frame::group(ui.style())
        .rounding(egui::Rounding::same(10.0))
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_min_height(180.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.strong(format!("Checking {service_name} over SSH…"));
            });
            ui.add_space(8.0);
            for check in [
                "SSH host",
                "Operating system and service package",
                "Service state",
                "Listening port and bind address",
                "Protocol handshake",
            ] {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("◌").color(ui.visuals().weak_text_color()));
                    ui.label(egui::RichText::new(check).color(ui.visuals().weak_text_color()));
                });
            }
        });
}

fn show_manual_commands(
    ui: &mut egui::Ui,
    title: &str,
    commands: &[String],
    copied: &mut Option<Instant>,
    palette: &crate::theme::ThemePalette,
) {
    egui::CollapsingHeader::new(title)
        .id_salt(title)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if ui
                .add(compact_tonal_button(
                    "Copy all",
                    tonal_fill(palette.bg_card, palette.accent, 14.0),
                    palette.accent_text,
                ))
                .clicked()
            {
                ui.ctx().copy_text(commands.join("\n"));
                *copied = Some(Instant::now());
            }
            if copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
                ui.label(egui::RichText::new("Copied").small().color(palette.success));
            } else {
                *copied = None;
            }
            ui.add_space(8.0);
            for (index, command) in commands.iter().enumerate() {
                ui.push_id((title, index), |ui| {
                    egui::Frame::none()
                        .fill(tier_fill(palette, 3))
                        .rounding(Rounding::same(8.0))
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_top(|ui| {
                                ui.set_width(ui.available_width());
                                let code_width = (ui.available_width() - 40.0).max(80.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(code_width, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(code_width);
                                        egui::ScrollArea::horizontal()
                                            .id_salt((title, index, "command"))
                                            .auto_shrink([false, true])
                                            .show(ui, |ui| {
                                                ui.monospace(command);
                                            });
                                    },
                                );
                                ui.add_space(6.0);
                                if icon_button(ui, crate::lucide::COPY, "Copy command", palette)
                                    .clicked()
                                {
                                    ui.ctx().copy_text(command.clone());
                                    *copied = Some(Instant::now());
                                }
                            });
                        });
                    ui.add_space(6.0);
                });
            }
        });
}
