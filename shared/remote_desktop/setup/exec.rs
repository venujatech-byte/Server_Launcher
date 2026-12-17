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
            let command = if input.is_empty() {
                crate::remote::build_ssh_command(&host, remote_command)
            } else {
                crate::remote::build_ssh_pipe_command(&host, remote_command)
            };
            output::run(command, timeout, input, input_secret.as_deref().map(String::as_str), |line| {
                report.borrow_mut()(ActionEvent::Output(line));
            })
        },
    )
}

include!("exec/package_preview.rs");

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
    crate::remote::validate_password_line(password)?;
    let command = crate::remote::build_ssh_pipe_command(host, "sudo -k -S -p '' -- true");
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

include!("exec/tests.rs");
