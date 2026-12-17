pub(super) fn windows_vnc_service(name: &str) -> Option<&'static str> {
    ["tvnserver", "uvnc_service", "vncserver", "winvnc", "TigerVNC"]
        .into_iter()
        .find(|supported| supported.eq_ignore_ascii_case(name))
}

fn windows_service_plan(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    if super::registry::resolve(report) != super::registry::Release::Listed {
        return Err("This Windows release is unsupported for automated actions. See the manual instructions.");
    }
    if intent == Intent::DisableWindowsRdp {
        if protocol != DesktopProtocol::Rdp
            || super::registry::resolve(report) != super::registry::Release::Listed
            || report.windows_home_edition != Some(false)
            || report.windows_admin != Some(true)
            || report.rdp.connection_enabled != Some(true)
            || report.rdp.unit_present != Some(true)
        {
            return Err("Requires enabled Windows Remote Desktop on a listed edition and an elevated SSH account.");
        }
        return Ok(ActionPlan {
            summary: "Disable Windows Remote Desktop",
            steps: vec![ActionStep {
                id: "disable-windows-rdp",
                title: "Disable Remote Desktop and stop TermService",
                command: Cow::Borrowed("setup-windows-rdp-disable"),
                effect: "Sets fDenyTSConnections to 1, stops TermService, and disables its startup. A policy-managed setting is left to the administrator.",
                needs_root: false,
                undo_note: "Use Windows Remote Desktop settings to re-enable access after reviewing network restrictions.",
            }],
            warnings: vec!["Experimental. Active Remote Desktop sessions may disconnect. Review the impact before running.".into()],
        });
    }
    let service = report.service(protocol);
    if report.windows_admin != Some(true) || service.installed != Some(true) {
        return Err("Review the Windows manual steps. Automation requires an installed service and an elevated SSH session.");
    }
    let name = match protocol {
        DesktopProtocol::Rdp if intent == Intent::Stop => "TermService",
        DesktopProtocol::Rdp => return Err("Starting Windows Remote Desktop is manual. Review tunnel-only access in Manual steps."),
        DesktopProtocol::Vnc => service.windows_service.as_deref()
            .and_then(windows_vnc_service)
            .ok_or("A single supported Windows VNC service must be identified.")?,
    };
    let (id, title, effect) = match intent {
        Intent::Start => ("start", "Start Windows service", "Starts the detected Windows service."),
        Intent::Stop => ("stop", "Stop Windows service", "Stops the detected Windows service and may disconnect active sessions."),
        Intent::Restart => ("restart", "Restart Windows service", "Restarts the detected Windows service and may disconnect active sessions."),
        _ => return Err("Use Windows settings or the vendor installer for this operation."),
    };
    Ok(ActionPlan {
        summary: title,
        steps: vec![ActionStep {
            id,
            title,
            command: Cow::Owned(format!("windows-service {id} {name}")),
            effect,
            needs_root: false,
            undo_note: "Use the reviewed service controls to change its state again.",
        }],
        warnings: vec!["Review the service configuration and listener exposure before starting it.".into()],
    })
}
