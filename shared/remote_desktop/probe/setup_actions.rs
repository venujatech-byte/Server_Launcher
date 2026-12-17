fn append_setup_output(buffer: &mut String, text: &str) {
    if buffer.ends_with('\r') {
        buffer.pop();
        if text != "\n" {
            if let Some(newline) = buffer.rfind('\n') {
                buffer.truncate(newline + 1);
            } else {
                buffer.clear();
            }
        }
    }
    let mut chars = text.chars().peekable();
    let mut width = 0;
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for code in chars.by_ref() {
                if ('@'..='~').contains(&code) {
                    break;
                }
            }
        } else if matches!(c, '\r' | '\n') {
            if c == '\n' && buffer.ends_with('\r') {
                buffer.pop();
            }
            buffer.push(c);
            width = 0;
        } else if !c.is_control() || c == '\t' {
            if buffer.ends_with('\r') {
                buffer.pop();
                if let Some(newline) = buffer.rfind('\n') {
                    buffer.truncate(newline + 1);
                } else {
                    buffer.clear();
                }
                width = 0;
            }
            if width < 512 {
                buffer.push(c);
                width += 1;
            }
        }
    }
    if !text.ends_with('\r') && !text.ends_with('\n') {
        buffer.push('\n');
    }
    let excess = buffer.len().saturating_sub(24 * 1024);
    if excess > 0 {
        let boundary = buffer.char_indices().find(|(i, _)| *i >= excess)
            .map_or(buffer.len(), |(i, _)| i);
        buffer.drain(..boundary);
    }
}

fn setup_action_plan(
    host: &crate::config::SshRemoteHost,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: super::setup::plan::Intent,
) -> Result<super::setup::plan::ActionPlan, String> {
    if report.scan_issue.is_some() {
        return Err("Scan again for a complete inventory before running setup actions.".into());
    }
    if matches!(intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) {
        let packages = super::setup::model::XFCE_REMOVAL_PACKAGES.iter().copied()
            .filter(|name| report.installed_packages.iter().any(|package| package.name == *name))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        return super::setup::plan::build_desktop_removal_plan(
            report, &packages, intent == Intent::RemoveDesktopData,
        ).map_err(str::to_owned);
    }
    let mut plan = super::setup::plan::build_plan(report, protocol, intent)
        .map_err(str::to_owned)?;
    if intent == super::setup::plan::Intent::Uninstall
        && report.os_id.as_deref() != Some("windows")
    {
        if let Ok(packages) = super::setup::ownership::owned_component_companions(
            host, report, protocol,
        ) {
            super::setup::ownership::append_owned_removal_packages(&mut plan, &packages);
        }
    }
    if matches!(intent, Intent::Uninstall | Intent::UninstallReset)
        && report.os_id.as_deref() != Some("windows")
    {
        plan.warnings.push(super::setup::ownership::uninstall_warning(host, report, protocol));
    }
    Ok(plan)
}

fn setup_install_missing(
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: super::setup::plan::Intent,
) -> bool {
    use super::setup::plan::Intent;
    match intent {
        Intent::InstallAndStart => report.service(protocol).installed == Some(false),
        Intent::InstallDesktop => {
            report.package_scan_complete == Some(true) && !report.has_xfce_session()
        }
        Intent::ConfigureSession => match protocol {
            DesktopProtocol::Rdp => report.rdp_session_file == Some(false),
            DesktopProtocol::Vnc => report.vnc_session_file == Some(false),
        },
        Intent::InstallAudio => report.xrdp_audio_installed == Some(false),
        Intent::InstallVncClipboard => report.package_scan_complete == Some(true)
            && !report.installed_packages.iter().any(|package| package.name == "xclip"),
        _ => false,
    }
}

fn setup_manual_uninstall_available(
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: super::setup::plan::Intent,
) -> bool {
    intent == super::setup::plan::Intent::Uninstall
        && (report.service(protocol).installed == Some(true)
            || report.package_scan_complete != Some(true))
}

fn vnc_setup_status(report: &super::setup::model::ServiceInventoryReport) -> &'static str {
    let vnc = &report.vnc;
    if report.handshake(DesktopProtocol::Vnc).is_some_and(Result::is_ok)
        || vnc.unit_active == Some(true)
        || vnc.manual_process == Some(true)
        || report.vnc_display_one_unit_active == Some(true)
    {
        "Running"
    } else if vnc.installed == Some(false) {
        "Not installed"
    } else if vnc.installed == Some(true)
        && vnc.listener_scan_complete
        && vnc.listeners.is_empty()
        && vnc.manual_process == Some(false)
        && (vnc.unit_active == Some(false) || vnc.unit_present == Some(false))
    {
        "Not running"
    } else {
        "Unknown"
    }
}

fn tiger_vnc_setup_step(
    report: &super::setup::model::ServiceInventoryReport,
) -> Option<(&'static str, Intent)> {
    use super::setup::plan;
    let protocol = DesktopProtocol::Vnc;
    if report.vnc.installed != Some(true)
        || vnc_setup_status(report) == "Running"
    {
        return None;
    }

    [
        ("Start TigerVNC", Intent::Start),
        ("Configure the VNC desktop session", Intent::ConfigureSession),
        ("Set the VNC password", Intent::SetVncPassword),
        ("Install XFCE", Intent::InstallDesktop),
    ]
    .into_iter()
    .find(|(_, intent)| plan::build_plan(report, protocol, *intent).is_ok())
}

fn setup_button(
    label: &str,
    glyph: &str,
    destructive: bool,
    enabled: bool,
    palette: &crate::theme::ThemePalette,
) -> egui::Button<'static> {
    let (fill, text) = if !enabled {
        (palette.bg_subtle, palette.text_muted)
    } else if destructive {
        (palette.danger_subtle, palette.danger)
    } else {
        (palette.accent, palette.accent_text)
    };
    egui::Button::new(egui::RichText::new(format!("{glyph}  {label}")).size(11.0).strong().color(text))
        .fill(fill)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(8.0))
        .min_size(egui::vec2(0.0, 28.0))
}

fn setup_tooltip(ui: &mut egui::Ui, palette: &crate::theme::ThemePalette, title: &str, detail: &str) {
    ui.set_max_width(220.0);
    egui::Frame::none()
        .fill(tier_fill(palette, 4))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(9.0, 7.0))
        .shadow(egui::epaint::Shadow {
            offset: egui::vec2(0.0, 4.0),
            blur: 12.0,
            spread: 0.0,
            color: Color32::from_black_alpha(135),
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(egui::RichText::new(title).size(11.5).strong().color(palette.text_primary));
            ui.add(egui::Label::new(
                egui::RichText::new(detail).size(10.5).color(palette.text_secondary),
            ).wrap());
        });
}
