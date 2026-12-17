pub(crate) fn build_restore_plan(
    report: &ServiceInventoryReport,
    prior_active: Option<bool>,
    prior_enabled: Option<bool>,
    current_active: Option<bool>,
    current_enabled: Option<bool>,
    configured_loopback: Option<bool>,
) -> Result<ActionPlan, &'static str> {
    if super::registry::resolve(report) != super::registry::Release::Listed
        || super::registry::protocol_manual_only(report, DesktopProtocol::Rdp)
    {
        return Err("This OS release is unsupported for automated actions. See the manual instructions.");
    }
    let (Some(prior_active), Some(prior_enabled), Some(current_active), Some(current_enabled)) =
        (prior_active, prior_enabled, current_active, current_enabled)
    else {
        return Err("The previous or current xrdp service state is unknown; Undo is unavailable.");
    };

    if ((prior_active && !current_active) || (prior_enabled && !current_enabled))
        && configured_loopback != Some(true)
    {
        return Err("Confirm a loopback-only xrdp configuration before restoring running or boot-enabled state.");
    }
    let mut steps = Vec::new();
    if current_active != prior_active {
        let (id, title, command) = if prior_active {
            ("restore-start", "Restore running state", "sudo systemctl start xrdp.service")
        } else {
            ("restore-stop", "Restore stopped state", "sudo systemctl stop xrdp.service")
        };
        steps.push(restore_step(id, title, command));
    }
    if current_enabled != prior_enabled {
        let (id, title, command) = if prior_enabled {
            ("restore-enable", "Restore enabled-at-boot state", "sudo systemctl enable xrdp.service")
        } else {
            ("restore-disable", "Restore disabled-at-boot state", "sudo systemctl disable xrdp.service")
        };
        steps.push(restore_step(id, title, command));
    }
    if steps.is_empty() {
        return Err("xrdp already matches the state recorded before the last action.");
    }
    Ok(ActionPlan {
        summary: "Restore the xrdp state observed before the last action",
        steps,
        warnings: Vec::new(),
    })
}

fn restore_step(id: &'static str, title: &'static str, command: &'static str) -> ActionStep {
    ActionStep {
        id,
        title,
        command: Cow::Borrowed(command),
        effect: "Restores the prior active/enabled service state; package changes are not reversed.",
        needs_root: true,
        undo_note: "Restores the observed state from before the app action.",
    }
}
