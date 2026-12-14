use super::plan::ActionPlan;
use crate::config::SshRemoteHost;
use std::time::Duration;

pub(in crate::remote_desktop) mod output;
pub(crate) use output::run as stream_command;
use std::sync::atomic::{AtomicBool, Ordering};
use zeroize::{Zeroize, Zeroizing};

pub(crate) enum ActionEvent {
    StepStarted { index: usize, total: usize, title: &'static str },
    StepFinished { index: usize, total: usize, title: &'static str, output: String },
    Output(String),
    HistoryWarning(String),
    UnusedAptPackages(Vec<String>),
    Finished {
        result: Result<usize, String>,
        completed_step_titles: Vec<String>,
        total_steps: usize,
        verified_loopback_port: Option<u16>,
    },
}

/// Run only the fixed commands in a plan after the caller has obtained approval.
pub(crate) fn run_approved_plan(
    host: &SshRemoteHost,
    plan: &ActionPlan,
    password: Option<Zeroizing<String>>,
    vnc_password: Option<Zeroizing<String>>,
    cancel: &AtomicBool,
    mut report: impl FnMut(ActionEvent),
) -> Result<usize, String> {
    let mut host = super::detect::setup_ssh_host(host);
    host.strict_host_key = true;
    let password = if host.user != "root" {
        match password {
            Some(password) if !sudo_is_passwordless(&host)? => {
                validate_sudo_password(&host, &password)?;
                Some(password)
            }
            _ => None,
        }
    } else {
        None
    };
    let needs_vnc_password = plan.steps.iter().any(|step| step.id == "vnc-password");
    if needs_vnc_password != vnc_password.is_some() {
        return Err("The TigerVNC password input is missing or not expected for this plan.".into());
    }
    if vnc_password.as_deref().is_some_and(|value| !super::plan::valid_vnc_password(value)) {
        return Err("TigerVNC passwords must contain 6 to 8 printable ASCII characters.".into());
    }
    verify_apt_removal(&host, plan, password.as_deref().map(String::as_str), &mut report)?;
    verify_apk_removal(&host, plan, password.as_deref().map(String::as_str), &mut report)?;
    let recheck_vnc = if plan.steps.iter().any(|step| step.id == "stop-vnc-for-uninstall") {
        plan.steps.iter().find(|step| step.id == "uninstall")
            .map(|step| command_for_step(step, host.user == "root", password.is_some()))
            .transpose()?
    } else {
        None
    };
    let desktop_cleanup = plan.steps.iter().find(|step| step.id == "delete-xfce-data")
        .map(|step| command_for_step(step, host.user == "root", password.is_some()))
        .transpose()?;
    let report = std::cell::RefCell::new(report);
    let sudo_secret = password.clone();
    let input_secret = vnc_password.clone().or_else(|| sudo_secret.clone());
    run_approved_plan_with(
        host.user == "root",
        plan,
        password,
        vnc_password,
        cancel,
        |event| report.borrow_mut()(event),
        |remote_command, timeout, input| {
            if recheck_vnc.as_deref() == Some(remote_command) {
                report.borrow_mut()(ActionEvent::Output("Checking that TigerVNC stopped before package removal.\n".into()));
                let inventory = super::detect::scan(&host, super::detect::SERVICE_SCAN_TIMEOUT)
                    .map_err(|error| std::io::Error::other(format!("Could not confirm TigerVNC stopped: {error}")))?;
                let service = &inventory.vnc;
                if !service.listener_scan_complete || !service.listeners.is_empty()
                    || !service.displays.is_empty() || service.manual_process != Some(false)
                    || !(service.unit_present == Some(false)
                        || (service.unit_active == Some(false) && service.unit_enabled == Some(false)))
                {
                    return Err(std::io::Error::other("TigerVNC still has a session, listener or active service, or its state is unknown. No package removal command ran."));
                }
            }
            if desktop_cleanup.as_deref() == Some(remote_command) {
                let inventory = super::detect::scan(&host, super::detect::SERVICE_SCAN_TIMEOUT)
                    .map_err(|error| std::io::Error::other(format!("Could not verify XFCE removal before deleting settings: {error}")))?;
                if !inventory.xfce_removal_verified() {
                    return Err(std::io::Error::other("XFCE removal is incomplete. The SSH user's settings were preserved."));
                }
            }
            let command = crate::remote::build_ssh_command(&host, remote_command);
            output::run(command, timeout, input, input_secret.as_deref().map(String::as_str), |line| {
                report.borrow_mut()(ActionEvent::Output(line));
            })
        },
    )
}

pub(crate) fn unused_apt_packages(host: &SshRemoteHost) -> Result<Vec<String>, String> {
    let mut host = super::detect::setup_ssh_host(host);
    host.strict_host_key = true;
    // This read-only preview requires no sudo. The selected transaction is
    // checked again using the same privileges as the actual removal.
    let command = crate::remote::build_ssh_command(
        &host, "env LC_ALL=C apt-get --simulate -o Debug::NoLocking=true autoremove",
    );
    let output = crate::remote::ssh_probe_output(Some(&host), command, Duration::from_secs(20))
        .map_err(|error| format!("Could not read unused APT packages: {error}"))?;
    if !output.status.success() {
        return Err("APT could not preview unused packages.".into());
    }
    parse_unused_apt_packages(&String::from_utf8_lossy(&output.stdout))
}

fn parse_unused_apt_packages(output: &str) -> Result<Vec<String>, String> {
    let mut packages = std::collections::BTreeSet::new();
    for line in output.lines() {
        let mut fields = line.split_ascii_whitespace();
        match fields.next() {
            Some("Remv") => {
                let package = fields.next().filter(|name| valid_apt_package_name(name))
                    .ok_or("APT listed an invalid package name.")?;
                packages.insert(package.to_owned());
                if packages.len() > 512 {
                    return Err("APT listed too many unused packages for a safe review.".into());
                }
            }
            Some("Purg" | "Inst" | "Conf") => return Err("APT preview included unexpected package changes.".into()),
            _ => {}
        }
    }
    Ok(packages.into_iter().collect())
}

pub(super) fn valid_apt_package_name(name: &str) -> bool {
    let mut segments = name.split(':');
    let valid_segment = |segment: &str| {
        segment.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && segment.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"+.-".contains(&byte))
    };
    segments.next().is_some_and(valid_segment)
        && segments.next().is_none_or(valid_segment)
        && segments.next().is_none()
}

fn verify_apt_removal(
    host: &SshRemoteHost,
    plan: &ActionPlan,
    secret: Option<&str>,
    report: &mut impl FnMut(ActionEvent),
) -> Result<(), String> {
    for step in plan.steps.iter().filter(|step| {
        step.id == "uninstall" && step.command.split_whitespace().any(|arg| arg == "apt-get")
    }) {
        let packages = apt_removal_packages(&step.command)?;
        if plan.summary == super::plan::APT_DEPENDENCY_REMOVAL {
            let unused = unused_apt_packages(host)?;
            if packages.iter().any(|package| !unused.contains(package)) {
                return Err("The selected packages are no longer all reported unused by APT. Review them again before removing anything.".into());
            }
        }
        let purge = step.command.split_ascii_whitespace().any(|token| token == "purge");
        let display_packages = packages.join(", ");
        let mut simulation = step.clone();
        simulation.command = step.command
            .replacen("sudo env ", "sudo env LC_ALL=C ", 1)
            .replacen(" -o DPkg::Lock::Timeout=60", "", 1)
            .replacen("apt-get ", "apt-get --simulate -o Debug::NoLocking=true ", 1)
            .into();
        let command = command_for_step(&simulation, host.user == "root", secret.is_some())?;
        let mut input = Zeroizing::new(Vec::new());
        if let Some(secret) = secret {
            input.extend_from_slice(secret.as_bytes());
            input.push(b'\n');
        }
        const PREVIEW_TIMEOUT: Duration = Duration::from_secs(90);
        report(ActionEvent::Output(format!(
            "Previewing APT removal for {display_packages} without taking package locks (up to {} seconds)…",
            PREVIEW_TIMEOUT.as_secs(),
        )));
        let command = crate::remote::build_ssh_command(host, &command);
        let mut lines = Vec::new();
        let result = output::run(command, PREVIEW_TIMEOUT, &input, secret, |line| {
            report(ActionEvent::Output(line.clone()));
            lines.push(line);
        })
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::TimedOut {
                format!("APT removal preview timed out after {} seconds. No removal commands ran.", PREVIEW_TIMEOUT.as_secs())
            } else {
                format!("Could not preview APT removal: {error}")
            }
        })?;
        if !result.status.success() {
            let detail = String::from_utf8_lossy(&result.stderr);
            return Err(format!("APT removal preview failed ({}): {detail}", result.status));
        }
        check_apt_removal(&packages, purge, lines.iter().map(String::as_str))?;
        report(ActionEvent::Output(format!("APT preview confirms removal of {display_packages} only.")));
    }
    Ok(())
}

fn verify_apk_removal(
    host: &SshRemoteHost,
    plan: &ActionPlan,
    secret: Option<&str>,
    report: &mut impl FnMut(ActionEvent),
) -> Result<(), String> {
    for step in plan.steps.iter().filter(|step| {
        step.id == "uninstall" && step.command.split_ascii_whitespace().any(|arg| arg == "apk")
    }) {
        let packages = apk_removal_packages(&step.command)?;
        let display_packages = packages.join(", ");
        let mut simulation = step.clone();
        simulation.command = format!(
            "sudo env LC_ALL=C apk --no-network --simulate del {}",
            packages.join(" ")
        )
        .into();
        let command = command_for_step(&simulation, host.user == "root", secret.is_some())?;
        let mut input = Zeroizing::new(Vec::new());
        if let Some(secret) = secret {
            input.extend_from_slice(secret.as_bytes());
            input.push(b'\n');
        }
        report(ActionEvent::Output(format!(
            "Checking APK removal plan for {display_packages}…"
        )));
        let command = crate::remote::build_ssh_command(host, &command);
        let mut lines = Vec::new();
        let result = output::run(command, Duration::from_secs(30), &input, secret, |line| {
            lines.push(line);
        })
        .map_err(|error| format!("Could not preview APK removal: {error}"))?;
        for line in &lines {
            report(ActionEvent::Output(line.clone()));
        }
        if !result.status.success() {
            let detail = String::from_utf8_lossy(&result.stderr);
            return Err(format!("APK removal preview failed ({}): {detail}", result.status));
        }
        check_apk_removal(&packages, lines.iter().map(String::as_str))?;
        report(ActionEvent::Output(format!(
            "APK preview confirms only component-owned removals for {display_packages}."
        )));
    }
    Ok(())
}

fn apt_removal_packages(command: &str) -> Result<Vec<String>, String> {
    let mut tokens = command.split_ascii_whitespace();
    if !tokens.any(|token| matches!(token, "remove" | "purge")) {
        return Err("The approved APT plan is missing its removal action.".into());
    }
    if tokens.next() != Some("-y") {
        return Err("The approved APT removal has unexpected arguments.".into());
    }
    let packages = tokens.map(str::to_owned).collect::<Vec<_>>();
    if packages.is_empty() || packages.iter().any(|package| !valid_apt_package_name(package)) {
        return Err("The approved APT removal has an invalid package list.".into());
    }
    Ok(packages)
}

fn apk_removal_packages(command: &str) -> Result<Vec<String>, String> {
    let tokens = command.split_ascii_whitespace().collect::<Vec<_>>();
    if tokens.get(..4) != Some(["sudo", "apk", "--no-network", "del"].as_slice()) {
        return Err("The approved APK plan has unexpected removal arguments.".into());
    }
    let packages = tokens[4..].iter().map(|token| (*token).to_owned()).collect::<Vec<_>>();
    if packages.is_empty()
        || packages.iter().any(|package| {
            package.is_empty()
                || !package.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || b"+._-".contains(&byte)
                })
        })
    {
        return Err("The approved APK removal has an invalid package list.".into());
    }
    Ok(packages)
}

fn check_apk_removal<'a>(packages: &[String], lines: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let allowed = packages.iter().map(String::as_str).collect::<std::collections::HashSet<_>>();
    let primary = packages.first().ok_or("The approved APK removal package list is empty.")?;
    let mut removed = std::collections::HashSet::new();
    let mut operation_total = None;
    let mut operation_index = 0;
    for line in lines {
        if line.starts_with("Output limit reached") || line.starts_with("[Long output line omitted]") {
            return Err("APK preview exceeded the output limit.".into());
        }
        if !line.starts_with('(') || !line.contains(") ") {
            continue;
        }
        let (sequence, operation) = line
            .split_once(") ")
            .ok_or("APK preview returned a malformed package operation.")?;
        let sequence = sequence
            .strip_prefix('(')
            .ok_or("APK preview returned a malformed package operation.")?;
        let (index, total) = sequence
            .split_once('/')
            .ok_or("APK preview returned a malformed package operation.")?;
        let (Ok(index), Ok(total)) = (index.parse::<usize>(), total.parse::<usize>()) else {
            return Err("APK preview returned a malformed package operation sequence.".into());
        };
        if index == 0 || total == 0 || index != operation_index + 1
            || operation_total.is_some_and(|expected| expected != total)
        {
            return Err("APK preview returned an invalid package operation sequence.".into());
        }
        operation_index = index;
        operation_total = Some(total);
        let mut fields = operation.split_ascii_whitespace();
        match fields.next() {
            Some("Purging" | "Removing") => {
                let package = fields.next().unwrap_or_default();
                if !allowed.contains(package) || !removed.insert(package) {
                    let detail = line.escape_debug().take(200).collect::<String>();
                    return Err(format!("APK preview includes an unapproved package operation: {detail}"));
                }
            }
            Some(_) => {
                let detail = line.escape_debug().take(200).collect::<String>();
                return Err(format!("APK preview includes an unapproved package operation: {detail}"));
            }
            None => return Err("APK preview returned an empty package operation.".into()),
        }
    }
    if operation_total != Some(operation_index) || !removed.contains(primary.as_str()) {
        return Err(format!(
            "APK preview did not confirm removal of the selected package {primary}."
        ));
    }
    Ok(())
}

fn check_apt_removal<'a>(packages: &[String], purge: bool, lines: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let mut removals = std::collections::BTreeSet::new();
    for line in lines {
        let mut fields = line.split_ascii_whitespace();
        match fields.next() {
            Some(operation) if operation == if purge { "Purg" } else { "Remv" } => {
                let package = fields.next().unwrap_or_default();
                if !packages.iter().any(|expected| expected == package)
                    || !removals.insert(package.to_owned())
                {
                    let operation = line.escape_debug().take(200).collect::<String>();
                    return Err(format!("APT preview includes an unapproved operation: {operation}"));
                }
            }
            Some("Purg" | "Remv" | "Inst" | "Conf") => {
                let operation = line.escape_debug().take(200).collect::<String>();
                return Err(format!("APT preview includes an unapproved operation: {operation}"));
            }
            _ if line.starts_with("Output limit reached") || line.starts_with("[Long output line omitted]") => {
                return Err("APT preview exceeded the output limit.".into());
            }
            _ => {}
        }
    }
    if removals.len() == packages.len() && packages.iter().all(|package| removals.contains(package)) {
        Ok(())
    } else {
        Err(format!("APT preview could not confirm removal of {} only.", packages.join(", ")))
    }
}

fn run_approved_plan_with(
    is_root: bool,
    plan: &ActionPlan,
    password: Option<Zeroizing<String>>,
    vnc_password: Option<Zeroizing<String>>,
    cancel: &AtomicBool,
    mut report: impl FnMut(ActionEvent),
    mut run_step: impl FnMut(&str, Duration, &[u8]) -> std::io::Result<std::process::Output>,
) -> Result<usize, String> {
    let total = plan.steps.len();
    let commands = plan
        .steps
        .iter()
        .map(|step| {
            command_for_step(step, is_root, password.is_some())
                .map_err(|error| format!("{}: {error}", step.title))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut completed = 0;
    let mut removed_packages = false;
    for (index, (step, remote_command)) in plan.steps.iter().zip(&commands).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(format!("Cancelled after {completed} completed step(s)."));
        }
        report(ActionEvent::StepStarted { index: index + 1, total, title: step.title });
        let timeout = if matches!(step.id, "package-index" | "install" | "uninstall") {
            300
        } else {
            45
        };
        let mut input = Zeroizing::new(Vec::new());
        if step.id == "vnc-password" {
            if let Some(password) = vnc_password.as_ref() {
                input.extend_from_slice(password.as_bytes());
                input.push(b'\n');
            }
        } else if step.needs_root && !is_root {
            if let Some(password) = password.as_ref() {
                input.extend_from_slice(password.as_bytes());
                input.push(b'\n');
            }
        }
        let result = run_step(remote_command, Duration::from_secs(timeout), &input)
            .map_err(|error| format!("{} failed: {error}", step.title));
        input.zeroize();
        let optional_cleanup = removed_packages && step.id == "delete-xfce-data";
        let result = match result {
            Ok(result) => result,
            Err(error) if optional_cleanup => {
                report(ActionEvent::Output(format!("Optional XFCE cleanup: {error}\n")));
                continue;
            }
            Err(error) => return Err(error),
        };
        if !result.status.success() {
            let stderr = String::from_utf8_lossy(&result.stderr);
            let stdout = String::from_utf8_lossy(&result.stdout);
            let detail = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            let secret = if step.id == "vnc-password" { vnc_password.as_deref() } else { password.as_deref() };
            let detail = output_tail(&redact_secret(detail, secret.map(String::as_str)), 8 * 1024);
            let exit = result
                .status
                .code()
                .map_or_else(|| result.status.to_string(), |code| format!("exit {code}"));
            let error = if detail.is_empty() {
                format!("{} failed ({exit}).", step.title)
            } else {
                format!("{} failed ({exit}): {detail}", step.title)
            };
            if optional_cleanup {
                report(ActionEvent::Output(format!("Optional XFCE cleanup: {error}\n")));
                continue;
            }
            return Err(error);
        }
        removed_packages |= step.id == "uninstall";
        completed += 1;
        let output = String::from_utf8_lossy(&result.stdout);
        report(ActionEvent::StepFinished {
            index: index + 1,
            total,
            title: step.title,
            output: {
                let secret = if step.id == "vnc-password" { vnc_password.as_deref() } else { password.as_deref() };
                output_tail(&redact_secret(&output, secret.map(String::as_str)), 8 * 1024)
            },
        });
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(format!("Cancelled after {completed} completed step(s)."));
    }
    Ok(completed)
}

fn validate_sudo_password(
    host: &SshRemoteHost,
    password: &str,
) -> Result<(), String> {
    let mut input = Zeroizing::new(password.as_bytes().to_vec());
    input.push(b'\n');
    let command = crate::remote::build_ssh_command(host, "sudo -k -S -p '' -- true");
    let result = output::run(command, Duration::from_secs(20), &input, Some(password), |_| {})
        .map_err(|error| format!("Could not validate sudo access: {error}"));
    input.zeroize();
    let result = result?;
    if result.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&result.stderr);
    if crate::systemd::needs_sudo_password(&detail) {
        return Err("Sudo password was rejected. Re-enter it and try again.".into());
    }
    let detail = redact_secret(&detail, Some(password));
    Err(if detail.trim().is_empty() {
        "Sudo access could not be validated for this SSH user.".into()
    } else {
        format!("Sudo access could not be validated: {}", detail.trim())
    })
}

fn sudo_is_passwordless(host: &SshRemoteHost) -> Result<bool, String> {
    let command = crate::remote::build_ssh_command(host, "sudo -n -p '' -- true");
    crate::remote::ssh_probe_output(Some(host), command, Duration::from_secs(20))
        .map(|result| result.status.success())
        .map_err(|error| format!("Could not check sudo access: {error}"))
}

fn output_tail(output: &str, max_chars: usize) -> String {
    let mut tail = output.chars().rev().take(max_chars).collect::<Vec<_>>();
    tail.reverse();
    tail.into_iter().collect()
}

fn redact_secret(output: &str, secret: Option<&str>) -> String {
    match secret.filter(|secret| !secret.is_empty()) {
        Some(secret) => output.replace(secret, "[redacted]"),
        None => output.to_owned(),
    }
}

pub(crate) fn reviewed_powershell(step: &super::plan::ActionStep) -> Option<&'static str> {
    if step.needs_root {
        return None;
    }
    match step.command.as_ref() {
        "setup-windows-rdp-disable" => Some(include_str!("scripts/disable-windows-rdp.ps1")),
        _ => None,
    }
}

pub(crate) fn command_for_step(
    step: &super::plan::ActionStep,
    ssh_as_root: bool,
    has_sudo_password: bool,
) -> Result<String, String> {
    if step.command == "setup-delete-xfce-data" {
        if ssh_as_root || step.needs_root {
            return Err("XFCE settings can only be removed by their regular owner.".into());
        }
        let script = crate::remote::shell_quote(include_str!("scripts/remove-xfce.sh"));
        return Ok(format!("sh -c {script} setup-delete-xfce-data delete-data"));
    }
    if let Some(spec) = step.command.strip_prefix("stop-vnc-for-uninstall ") {
        let (wrapper, display) = spec.split_once(' ').ok_or("Invalid TigerVNC stop action.")?;
        if ssh_as_root || step.needs_root || !matches!(wrapper, "tigervncserver" | "vncserver") {
            return Err("Stopping a manual TigerVNC session requires its regular owner.".into());
        }
        let display = display.parse::<u16>().ok().filter(|value| *value <= 59535)
            .ok_or("Invalid TigerVNC display.")?;
        return Ok(format!("{wrapper} -kill :{display}"));
    }
    if let Some(mode) = step.command.strip_prefix("remove-vnc-password ") {
        if ssh_as_root || step.needs_root || !matches!(mode, "legacy" | "xdg") {
            return Err("TigerVNC password cleanup requires its regular owner and a known path.".into());
        }
        let script = crate::remote::shell_quote(include_str!("scripts/vnc-password.sh"));
        return Ok(format!("sh -c {script} remove-vnc-password {mode} remove"));
    }
    if !step.needs_root && !ssh_as_root {
        if let Some(mode) = step.command.strip_prefix("setup-vnc-password ").filter(|mode| matches!(*mode, "legacy" | "xdg")) {
            let script = include_str!("scripts/vnc-password.sh");
            return Ok(format!("sh -c {} setup-vnc-password {mode}", crate::remote::shell_quote(script)));
        }
        if let Some(mode) = step
            .command
            .strip_prefix("setup-rdp-xsession ")
            .filter(|mode| matches!(*mode, "debian" | "el" | "suse" | "alpine"))
        {
            let script = include_str!("scripts/rdp-xsession.sh");
            return Ok(format!(
                "sh -c {} setup-rdp-xsession {mode}",
                crate::remote::shell_quote(script)
            ));
        }
        if let Some(mode) = step
            .command
            .strip_prefix("remove-rdp-xsession ")
            .filter(|mode| matches!(*mode, "debian" | "el" | "suse" | "alpine"))
        {
            let script = include_str!("scripts/rdp-xsession.sh");
            return Ok(format!(
                "sh -c {} setup-rdp-xsession remove {mode}",
                crate::remote::shell_quote(script)
            ));
        }
    }
    if !step.needs_root && !ssh_as_root {
        let mode = match step.command.as_ref() {
            "setup-vnc-xstartup legacy" => Some("legacy"),
            "setup-vnc-xstartup xdg" => Some("xdg"),
            "setup-vnc-xstartup fedora" => Some("fedora"),
            "setup-vnc-xstartup rpm-legacy" => Some("rpm-legacy"),
            "setup-vnc-xstartup rpm-xdg" => Some("rpm-xdg"),
            _ => None,
        };
        if let Some(mode) = mode {
            let script = include_str!("scripts/vnc-xstartup.sh");
            return Ok(format!("sh -c {} setup-vnc-xstartup {mode}", crate::remote::shell_quote(script)));
        }
        let mode = step.command.strip_prefix("remove-vnc-xstartup ").filter(|mode| {
            matches!(*mode, "legacy" | "xdg" | "fedora" | "rpm-legacy" | "rpm-xdg")
        });
        if let Some(mode) = mode {
            let script = include_str!("scripts/vnc-xstartup.sh");
            return Ok(format!("sh -c {} setup-vnc-xstartup remove {mode}", crate::remote::shell_quote(script)));
        }
    }
    if step.command == "setup-vnc-display-one-mapping" {
        if ssh_as_root || !step.needs_root {
            return Err("Use a regular SSH account with sudo to create the TigerVNC user mapping.".into());
        }
        let script = include_str!("scripts/vnc-display-one-mapping.sh");
        let command = format!(
            "sh -c {} setup-vnc-display-one-mapping",
            crate::remote::shell_quote(script)
        );
        return Ok(if has_sudo_password {
            format!("sudo -k -S -p '' -- {command}")
        } else {
            format!("sudo -n -- {command}")
        });
    }
    if let Some(script) = reviewed_powershell(step) {
        return Ok(super::detect::powershell(script));
    }
    if let Some(spec) = step.command.strip_prefix("windows-service ") {
        let (verb, name) = spec.split_once(' ').ok_or("Invalid Windows service action.")?;
        let name = if name == "TermService" {
            if verb != "stop" {
                return Err("Starting Windows Remote Desktop requires manual review of tunnel-only access.".into());
            }
            "TermService"
        } else {
            super::plan::windows_vnc_service(name).ok_or("Unsupported Windows service.")?
        };
        let (cmdlet, state) = match verb {
            "start" => ("Start-Service", "Running"),
            "stop" => ("Stop-Service", "Stopped"),
            "restart" => ("Restart-Service", "Running"),
            _ => return Err("Unsupported Windows service action.".into()),
        };
        return Ok(super::detect::powershell(&format!(
            "$ErrorActionPreference='Stop'; {cmdlet} -Name '{name}'; (Get-Service -Name '{name}').WaitForStatus('{state}', [TimeSpan]::FromSeconds(25))"
        )));
    }
    let reset_xrdp = step.command == "sudo setup-reset-xrdp";
    if reset_xrdp && !step.needs_root {
        return Err("Cleaning XRDP configuration requires administrative access.".into());
    }
    let end_xrdp_sessions = step.command == "sudo setup-end-xrdp-sessions";
    if end_xrdp_sessions && !step.needs_root {
        return Err("Ending XRDP sessions requires administrative access.".into());
    }
    let guarded_bind = step.command == "sudo setup-bind-ubuntu-xrdp";
    let existing_bind = step.command == "sudo setup-bind-existing-ubuntu-xrdp";
    if (guarded_bind || existing_bind) && !step.needs_root {
        return Err("Configuring XRDP loopback requires administrative access.".into());
    }
    let guarded_install = step.command.strip_prefix("sudo setup-fresh-ubuntu-xrdp ");
    let command = if let Some(command) = guarded_install {
        if !step.needs_root
            || command != "env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 --no-remove install -y xrdp xorgxrdp dbus-x11"
        {
            return Err("Unexpected clean Ubuntu XRDP install command.".into());
        }
        std::borrow::Cow::Owned(format!("sudo {command}"))
    } else {
        std::borrow::Cow::Borrowed(step.command.as_ref())
    };
    let (program, args) = parse_fixed_command(&command)?;
    let quoted = std::iter::once(program)
        .chain(args.iter().copied())
        .map(crate::remote::shell_quote)
        .collect::<Vec<_>>()
        .join(" ");
    let quoted = if step.command == "sudo setup-sign-out-xfce" && step.needs_root {
        let script = crate::remote::shell_quote(include_str!("scripts/sign-out-xfce.sh"));
        format!("sh -c {script} setup-sign-out-xfce")
    } else if step.command == "sudo setup-check-xfce-sessions" && step.needs_root {
        let script = crate::remote::shell_quote(include_str!("scripts/remove-xfce.sh"));
        format!("sh -c {script} setup-check-xfce-sessions")
    } else if reset_xrdp {
        let script = crate::remote::shell_quote(include_str!("scripts/reset-xrdp.sh"));
        format!("sh -c {script} setup-reset-xrdp")
    } else if end_xrdp_sessions {
        let script = crate::remote::shell_quote(include_str!("scripts/end-xrdp-sessions.sh"));
        format!("sh -c {script} setup-end-xrdp-sessions")
    } else if guarded_bind || existing_bind || guarded_install.is_some() {
        let script = crate::remote::shell_quote(include_str!("scripts/fresh-ubuntu-xrdp.sh"));
        if guarded_bind {
            format!("sh -c {script} setup-fresh-ubuntu-xrdp bind")
        } else if existing_bind {
            format!("sh -c {script} setup-fresh-ubuntu-xrdp bind-existing")
        } else {
            format!("sh -c {script} setup-fresh-ubuntu-xrdp install {quoted}")
        }
    } else {
        quoted
    };
    Ok(if step.needs_root && !ssh_as_root {
        if has_sudo_password {
            format!("sudo -k -S -p '' -- {quoted}")
        } else {
            format!("sudo -n -- {quoted}")
        }
    } else {
        quoted
    })
}

fn parse_fixed_command(command: &str) -> Result<(&str, Vec<&str>), String> {
    let command = command
        .strip_prefix("sudo ")
        .ok_or_else(|| "The approved plan contains an unexpected command.".to_string())?;
    let mut parts = command.split_whitespace();
    let program = parts
        .next()
        .ok_or_else(|| "The approved plan contains an empty command.".to_string())?;
    let args = parts.collect::<Vec<_>>();
    let allowed = |value: &str| {
        !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-./_=:".contains(&byte))
    };
    if !allowed(program) || args.iter().any(|arg| !allowed(arg)) {
        return Err("The approved plan contains unsupported command syntax.".into());
    }
    Ok((program, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_apt_preview_keeps_exact_package_names() {
        assert_eq!(
            parse_unused_apt_packages("Reading package lists…\nRemv libfuse2t64:amd64 [2.9]\nRemv tigervnc-common [1.13]\n").unwrap(),
            ["libfuse2t64:amd64", "tigervnc-common"],
        );
        assert!(parse_unused_apt_packages("Remv -y").is_err());
        assert!(parse_unused_apt_packages("Inst openssh-server [1]").is_err());
    }

    #[test]
    fn apt_preview_requires_only_the_approved_removal() {
        let one = vec!["xrdp".to_owned()];
        assert!(check_apt_removal(&one, false, ["Remv xrdp [1.0]"]).is_ok());
        assert!(check_apt_removal(&one, true, ["Purg xrdp [1.0]"]).is_ok());
        assert!(check_apt_removal(&one, true, ["Purg xrdp [1.0]", "Remv xfce4"]).is_err());
        let several = vec!["xrdp".to_owned(), "xorgxrdp".to_owned()];
        assert!(check_apt_removal(
            &several,
            false,
            ["Remv xrdp [1.0]", "Remv xorgxrdp [1.0]"]
        )
        .is_ok());
        for extra in ["Remv xorgxrdp [1.0]", "Remv xfce4 [1.0]", "Purg xrdp [1.0]", "Conf xfce4", "Output limit reached"] {
            assert!(check_apt_removal(&one, false, ["Remv xrdp [1.0]", extra]).is_err());
        }
        assert!(check_apt_removal(&one, false, ["Nothing to do"]).is_err());
        assert_eq!(
            apt_removal_packages(
                "sudo apt-get -o DPkg::Lock::Timeout=60 remove -y xrdp xorgxrdp"
            )
            .unwrap(),
            ["xrdp", "xorgxrdp"]
        );
    }

    #[test]
    fn apk_preview_rejects_unowned_or_non_removal_operations() {
        let approved = vec!["tigervnc".to_owned(), "tigervnc-openrc".to_owned()];
        assert!(check_apk_removal(
            &approved,
            ["(1/2) Purging tigervnc (1.16.2-r0)", "(2/2) Purging tigervnc-openrc (1.16.2-r0)"]
        )
        .is_ok());
        assert!(check_apk_removal(
            &approved,
            ["(1/2) Purging tigervnc (1.16.2-r0)", "(2/2) Purging libx11 (1.8.0-r0)"]
        )
        .is_err());
        assert!(check_apk_removal(
            &approved,
            ["(1/2) Purging tigervnc (1.16.2-r0)", "(2/2) Installing libx11 (1.8.0-r0)"]
        )
        .is_err());
        assert!(check_apk_removal(&approved, ["OK: 100 MiB in 50 packages"]).is_err());
        let observed = [
            "(1/7) Purging apk-tools (3.0.9-r0)",
            "(2/7) Purging ca-certificates-bundle (20261020-r0)",
            "(3/7) Purging libapk (3.0.9-r0)",
            "(4/7) Purging ssl_client (1.37.0-r30)",
            "(5/7) Purging zlib (1.3.2-r1)",
            "(6/7) Purging libssl3 (3.5.9-r0)",
            "(7/7) Purging libcrypto3 (3.5.9-r0)",
        ];
        assert!(check_apk_removal(&["apk-tools".into()], observed).is_err());
        assert!(check_apk_removal(
            &observed
                .iter()
                .filter_map(|line| line.split_ascii_whitespace().nth(2))
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            observed
        )
        .is_ok());
        assert_eq!(
            apk_removal_packages("sudo apk --no-network del tigervnc tigervnc-openrc").unwrap(),
            ["tigervnc", "tigervnc-openrc"]
        );
        assert!(apk_removal_packages("sudo apk --no-network del tigervnc; id").is_err());
    }

    #[test]
    fn accepts_only_simple_fixed_plan_commands() {
        assert_eq!(
            parse_fixed_command("sudo systemctl enable --now xrdp.service").unwrap(),
            ("systemctl", vec!["enable", "--now", "xrdp.service"])
        );
        assert_eq!(
            parse_fixed_command(
                "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 install -y xrdp"
            )
            .unwrap(),
            (
                "env",
                vec![
                    "DEBIAN_FRONTEND=noninteractive",
                    "apt-get",
                    "-o",
                    "DPkg::Lock::Timeout=60",
                    "install",
                    "-y",
                    "xrdp"
                ]
            )
        );
        for hostile in [
            "sudo systemctl start xrdp; id",
            "sudo systemctl $(id)",
            "sudo sh -c `id`",
        ] {
            assert!(parse_fixed_command(hostile).is_err());
        }
    }

    #[test]
    fn reviewed_command_matches_the_sudo_mode_that_will_run() {
        let step = super::super::plan::ActionStep {
            id: "start",
            title: "Start xrdp",
            command: "sudo systemctl start xrdp.service".into(),
            effect: "Starts xrdp now.",
            needs_root: true,
            undo_note: "Can be stopped again.",
        };
        assert_eq!(command_for_step(&step, true, false).unwrap(), "'systemctl' 'start' 'xrdp.service'");
        assert_eq!(command_for_step(&step, false, false).unwrap(), "sudo -n -- 'systemctl' 'start' 'xrdp.service'");
        assert_eq!(command_for_step(&step, false, true).unwrap(), "sudo -k -S -p '' -- 'systemctl' 'start' 'xrdp.service'");
    }

    #[test]
    fn linux_rdp_session_dispatch_accepts_only_reviewed_templates() {
        for (mode, marker) in [
            ("el", ".Xclients"),
            ("suse", ".xsession"),
            ("alpine", ".xinitrc"),
        ] {
            let step = super::super::plan::ActionStep {
                id: "rdp-xsession",
                title: "Create the user session file",
                command: format!("setup-rdp-xsession {mode}").into(),
                effect: "Creates the session file after checking the installed handoff.",
                needs_root: false,
                undo_note: "Remove only if unchanged.",
            };
            let command = command_for_step(&step, false, false).unwrap();
            assert!(command.ends_with(&format!(" setup-rdp-xsession {mode}")));
            assert!(command.contains(marker));
        }
    }

    #[test]
    fn owned_session_removal_dispatch_accepts_only_fixed_templates() {
        for (command, marker) in [
            ("remove-rdp-xsession alpine", "setup-rdp-xsession remove alpine"),
            ("remove-vnc-xstartup rpm-xdg", "setup-vnc-xstartup remove rpm-xdg"),
        ] {
            let step = super::super::plan::ActionStep {
                id: "remove-session",
                title: "Remove unchanged session files",
                command: command.into(),
                effect: "Removes only unchanged owned session files.",
                needs_root: false,
                undo_note: "Recreate from manual instructions.",
            };
            assert!(command_for_step(&step, false, false).unwrap().ends_with(marker));
        }
    }

    #[test]
    fn action_output_keeps_only_a_bounded_unicode_safe_tail() {
        assert_eq!(output_tail("αβγδε", 3), "γδε");
        assert_eq!(output_tail("short", 20), "short");
    }

    #[test]
    fn action_output_redacts_the_operation_password() {
        assert_eq!(
            redact_secret("received hunter2 from remote", Some("hunter2")),
            "received [redacted] from remote"
        );
        assert_eq!(redact_secret("ordinary output", Some("")), "ordinary output");
    }

    #[test]
    fn recognizes_sudo_authentication_failures_for_retry() {
        assert!(crate::systemd::needs_sudo_password("sudo: 1 incorrect password attempt"));
        assert!(!crate::systemd::needs_sudo_password("user is not in the sudoers file"));
    }

    #[cfg(unix)]
    fn fake_output(code: i32, stdout: &[u8], stderr: &[u8]) -> std::process::Output {
        use std::os::unix::process::ExitStatusExt;
        std::process::Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.to_vec(),
            stderr: stderr.to_vec(),
        }
    }

    #[cfg(unix)]
    fn sample_two_step_plan() -> ActionPlan {
        ActionPlan {
            summary: "Start xrdp",
            steps: vec![
                super::super::plan::ActionStep {
                    id: "start-sesman",
                    title: "Start xrdp-sesman",
                    command: "sudo systemctl start xrdp-sesman.service".into(),
                    effect: "Starts sesman",
                    needs_root: true,
                    undo_note: "Stop sesman",
                },
                super::super::plan::ActionStep {
                    id: "start-xrdp",
                    title: "Start xrdp",
                    command: "sudo systemctl start xrdp.service".into(),
                    effect: "Starts xrdp",
                    needs_root: true,
                    undo_note: "Stop xrdp",
                },
            ],
            warnings: vec![],
        }
    }

    #[cfg(unix)]
    #[test]
    fn invalid_later_command_prevents_all_steps_from_running() {
        let mut plan = sample_two_step_plan();
        plan.steps[1].command = "sudo systemctl start xrdp.service && true".into();
        let error = run_approved_plan_with(
            true,
            &plan,
            None,
            None,
            &AtomicBool::new(false),
            |_| panic!("invalid plan emitted an action event"),
            |_, _, _| panic!("invalid plan reached the runner"),
        )
        .unwrap_err();
        assert!(error.starts_with("Start xrdp:"));
    }

    #[cfg(unix)]
    #[test]
    fn fake_runner_emits_ordered_events_and_redacts_password() {
        let plan = sample_two_step_plan();
        let cancel = AtomicBool::new(false);
        let mut events = Vec::new();
        let mut seen_commands = Vec::new();
        let completed = run_approved_plan_with(
            false,
            &plan,
            Some(Zeroizing::new("hunter2".into())),
            None,
            &cancel,
            |event| match event {
                ActionEvent::StepStarted { index, total, title } => {
                    events.push(format!("start:{index}/{total}:{title}"));
                }
                ActionEvent::StepFinished { index, total, title, output } => {
                    assert!(!output.contains("hunter2"));
                    events.push(format!("finish:{index}/{total}:{title}:{output}"));
                }
                _ => {}
            },
            |cmd, _timeout, input| {
                assert!(!cmd.contains("hunter2"));
                assert_eq!(input, b"hunter2\n");
                seen_commands.push(cmd.to_owned());
                Ok(fake_output(0, b"ok hunter2", b""))
            },
        )
        .unwrap();
        assert_eq!(completed, 2);
        assert_eq!(seen_commands.len(), 2);
        assert_eq!(
            events,
            vec![
                "start:1/2:Start xrdp-sesman",
                "finish:1/2:Start xrdp-sesman:ok [redacted]",
                "start:2/2:Start xrdp",
                "finish:2/2:Start xrdp:ok [redacted]",
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn package_steps_outlast_the_apt_lock_wait() {
        for id in ["package-index", "install", "uninstall"] {
            let mut plan = sample_two_step_plan();
            plan.steps.truncate(1);
            plan.steps[0].id = id;
            let completed = run_approved_plan_with(
                true,
                &plan,
                None,
                None,
                &AtomicBool::new(false),
                |_| {},
                |_, timeout, _| {
                    assert!(timeout > Duration::from_secs(60));
                    Ok(fake_output(0, b"", b""))
                },
            )
            .unwrap();
            assert_eq!(completed, 1);
        }
    }

    #[cfg(unix)]
    #[test]
    fn fake_runner_reports_failure_and_cancellation_between_steps() {
        let plan = sample_two_step_plan();
        let cancel = AtomicBool::new(false);
        let err = run_approved_plan_with(
            false,
            &plan,
            Some(Zeroizing::new("hunter2".into())),
            None,
            &cancel,
            |_| {},
            |_cmd, _timeout, _input| Ok(fake_output(1, b"", b"denied hunter2")),
        )
        .unwrap_err();
        assert!(err.contains("Start xrdp-sesman failed"));
        assert!(!err.contains("hunter2"));

        let cancel_mid = AtomicBool::new(false);
        let err = run_approved_plan_with(
            false,
            &plan,
            None,
            None,
            &cancel_mid,
            |_| {},
            |_cmd, _timeout, _input| {
                cancel_mid.store(true, Ordering::Relaxed);
                Ok(fake_output(0, b"done", b""))
            },
        )
        .unwrap_err();
        assert_eq!(err, "Cancelled after 1 completed step(s).");
    }

    #[cfg(unix)]
    #[test]
    fn cancellation_is_reported_when_final_optional_cleanup_fails() {
        let mut plan = sample_two_step_plan();
        plan.steps[0].id = "uninstall";
        plan.steps[0].command = "sudo apt-get remove -y xfce4".into();
        plan.steps[1].id = "delete-xfce-data";
        plan.steps[1].command = "setup-delete-xfce-data".into();
        plan.steps[1].needs_root = false;

        for cleanup_result in [
            Ok(fake_output(1, b"", b"cleanup failed")),
            Err(std::io::Error::other("cleanup failed")),
        ] {
            let cancel = AtomicBool::new(false);
            let mut cleanup_result = Some(cleanup_result);
            let result = run_approved_plan_with(
                false,
                &plan,
                None,
                None,
                &cancel,
                |_| {},
                |command, _, _| {
                    if command.ends_with(" delete-data") {
                        cancel.store(true, Ordering::Relaxed);
                        cleanup_result.take().unwrap()
                    } else {
                        Ok(fake_output(0, b"", b""))
                    }
                },
            );
            assert_eq!(result.unwrap_err(), "Cancelled after 1 completed step(s).");
        }
    }

    #[cfg(unix)]
    #[test]
    fn vnc_password_is_sent_only_on_stdin_and_redacted_from_output() {
        let plan = ActionPlan {
            summary: "Set VNC password",
            steps: vec![super::super::plan::ActionStep {
                id: "vnc-password",
                title: "Create VNC password file",
                command: "setup-vnc-password legacy".into(),
                effect: "Writes TigerVNC's obfuscated password file.",
                needs_root: false,
                undo_note: "Remove it after stopping sessions.",
            }],
            warnings: vec![],
        };
        let mut output = String::new();
        run_approved_plan_with(
            false,
            &plan,
            None,
            Some(Zeroizing::new("secret7".into())),
            &AtomicBool::new(false),
            |event| {
                if let ActionEvent::StepFinished { output: text, .. } = event {
                    output = text;
                }
            },
            |command, _, input| {
                assert!(!command.contains("secret7"));
                assert_eq!(input, b"secret7\n");
                Ok(fake_output(0, b"created with secret7", b""))
            },
        ).unwrap();
        assert_eq!(output, "created with [redacted]");
    }
}
