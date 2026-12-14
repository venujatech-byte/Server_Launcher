impl ServerDetection {
    fn show_manual_steps(
        &mut self,
        ui: &mut egui::Ui,
        report: &super::setup::model::ServiceInventoryReport,
        protocol: DesktopProtocol,
        configured_port: u16,
        request_manual_scan: &mut bool,
        palette: &crate::theme::ThemePalette,
    ) {
        let mut manual_protocol = self.manual_protocol.unwrap_or(protocol);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut manual_protocol, DesktopProtocol::Rdp, "RDP");
            ui.selectable_value(&mut manual_protocol, DesktopProtocol::Vnc, "VNC");
        });
        self.manual_protocol = Some(manual_protocol);

        let protocol = manual_protocol;
        egui::Frame::none()
            .fill(tier_fill(palette, 2))
            .rounding(Rounding::same(12.0))
            .stroke(Stroke::NONE)
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Manual steps").size(14.0).strong().color(palette.text_primary));
                ui.add_space(8.0);
                let Some(instructions) = super::setup::manual::instructions(
                    report,
                    protocol,
                    if protocol == DesktopProtocol::Rdp {
                        report.rdp.configured_port.unwrap_or(3389)
                    } else {
                        configured_port
                    },
                ) else {
                    ui.label("No automatic guidance is available for this distribution. Use its official xrdp/TigerVNC documentation. The app will not guess package or service commands.");
                    return;
                };
                ui.label(instructions.note);
                if report.service(protocol).exposure() == super::setup::model::Exposure::AllInterfaces {
                    let guidance = match protocol {
                        DesktopProtocol::Rdp => "Use the xrdp documentation for your installed version to bind the listener to loopback. Verify the SSH tunnel before depending on it.",
                        DesktopProtocol::Vnc => "Use the TigerVNC documentation for your installed version to bind the session to loopback. Restarting the session disconnects its viewers.",
                    };
                    ui.label(guidance);
                }
                if !instructions.install.is_empty() {
                    show_manual_commands(ui, "Install manually", &instructions.install, &mut self.manual_copied, palette);
                }
                let (uninstall_note, uninstall_commands) =
                    super::setup::manual::uninstall_instructions(report, protocol);
                ui.label(uninstall_note);
                if !instructions.uninstall.is_empty() {
                    show_manual_commands(ui, "Uninstall detected packages", &instructions.uninstall, &mut self.manual_copied, palette);
                }
                show_manual_commands(ui, "Uninstall manually", &uninstall_commands, &mut self.manual_copied, palette);
                if !instructions.start.is_empty() {
                    show_manual_commands(ui, "Start manually", &instructions.start, &mut self.manual_copied, palette);
                }
                if !instructions.verify.is_empty() {
                    show_manual_commands(ui, "Verify", &instructions.verify, &mut self.manual_copied, palette);
                }
                if let Ok(plan) = super::setup::plan::build_plan(
                    report, protocol, super::setup::plan::Intent::Uninstall,
                ) {
                    for warning in &plan.warnings {
                        ui.colored_label(palette.warning, warning.as_str());
                    }
                    let commands: Vec<_> = plan.steps.iter()
                        .map(|step| step.command.to_string())
                        .collect();
                    show_manual_commands(ui, "Current automatic uninstall plan", &commands, &mut self.manual_copied, palette);
                }
                if report.os_id.as_deref() != Some("windows") {
                    let commands = super::setup::manual::xfce_uninstall_commands(report);
                    if !commands.is_empty() {
                        ui.weak("Log out of all XFCE sessions. Preview and review package changes before removing a manually installed desktop.");
                        show_manual_commands(ui, "Uninstall XFCE manually", &commands, &mut self.manual_copied, palette);
                    }
                }
                if ui.button("I did it manually, check again").clicked() {
                    *request_manual_scan = true;
                }
            });

        ui.add_space(8.0);
        ui.collapsing("OS reference", |ui| {
            let entries = super::setup::registry::references();
            if entries.is_empty() {
                ui.label("Installer reference unavailable.");
                return;
            }
            let current = self.manual_reference.unwrap_or(0).min(entries.len() - 1);
            let mut selected = current;
            egui::ComboBox::from_id_salt("setup_os_reference")
                .selected_text(&entries[current].label)
                .show_ui(ui, |ui| {
                    for (index, entry) in entries.iter().enumerate() {
                        ui.selectable_value(&mut selected, index, &entry.label);
                    }
                });
            self.manual_reference = Some(selected);
            let reference = &entries[selected];
            ui.weak(format!(
                "Priority {} · {} · RDP {} · VNC {}",
                reference.priority,
                reference.release,
                reference.rdp_difficulty,
                reference.vnc_difficulty,
            ));
            ui.weak(format!(
                "Init: {} · RDP service: {} · VNC service: {}",
                reference.init,
                reference.rdp_service,
                reference.vnc_service,
            ));
            ui.weak(format!(
                "Support: RDP {} · VNC {} · RDP audio: {} · VNC audio: Linux output over SSH",
                reference.rdp_support,
                reference.vnc_support,
                reference.rdp_audio,
            ));
            ui.label(&reference.note);
            for (title, protocol, port) in [
                ("RDP guide", DesktopProtocol::Rdp, 3389),
                ("VNC guide", DesktopProtocol::Vnc, 5901),
            ] {
                ui.collapsing(title, |ui| {
                    if let Some(instructions) = super::setup::manual::instructions(
                        &reference.report,
                        protocol,
                        port,
                    ) {
                        ui.label(instructions.note);
                        if !instructions.install.is_empty() {
                            show_manual_commands(ui, "Install", &instructions.install, &mut self.manual_copied, palette);
                        }
                        if !instructions.start.is_empty() {
                            show_manual_commands(ui, "Start", &instructions.start, &mut self.manual_copied, palette);
                        }
                        if !instructions.verify.is_empty() {
                            show_manual_commands(ui, "Verify", &instructions.verify, &mut self.manual_copied, palette);
                        }
                    } else {
                        ui.label("No automatic recipe is recorded; follow the distribution's official manual steps.");
                    }
                    let (note, commands) = super::setup::manual::uninstall_instructions(&reference.report, protocol);
                    ui.weak(note);
                    show_manual_commands(ui, "Uninstall", &commands, &mut self.manual_copied, palette);
                    if protocol == DesktopProtocol::Vnc {
                        ui.weak("VNC does not carry audio.");
                    }
                });
            }
        });
    }
}
