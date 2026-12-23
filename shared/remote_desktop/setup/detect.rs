use super::model::{parse_inventory, parse_inventory_for_display, ServiceInventoryReport};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{process::Output, time::{Duration, Instant}};

const WINDOWS_INVENTORY: &str = include_str!("scripts/detect.ps1");
const WINDOWS_PROBE: &str = "if ([Environment]::OSVersion.Platform -eq 'Win32NT') { 'SLD-Windows' }";

pub(crate) const SSH_SETUP_AUTH_GUIDANCE: &str =
    "Service Manager scans require passwordless SSH. If this host uses only a password, configure an SSH key or agent.";

pub(crate) const SERVICE_SCAN_TIMEOUT: Duration = Duration::from_secs(45);

pub(crate) const SCAN_OUTPUT_SEPARATOR: &str = "\n\nSSH output\n";

const DETECTION_SCRIPT: &str = include_str!("scripts/detect.sh");

pub(super) fn setup_ssh_host(
    host: &crate::config::SshRemoteHost,
) -> crate::config::SshRemoteHost {
    use zeroize::Zeroize;

    let mut host = host.clone();
    host.password.zeroize();
    host.remote_cwd.clear();
    host
}

/// A confirmed loopback route needs no package, desktop or service inventory.
pub(crate) fn has_local_listener(host: &crate::config::SshRemoteHost, port: u16, timeout: Duration) -> bool {
    let command = format!("ss -H -ltn 'sport = :{port}'");
    ssh(&setup_ssh_host(host), &command, None, timeout).is_ok_and(|output| {
        output.status.success() && local_listener(&output.stdout, port)
    })
}

fn local_listener(output: &[u8], port: u16) -> bool {
    let Ok(text) = std::str::from_utf8(output) else { return false };
    let port = port.to_string();
    text.lines().any(|line| {
        let mut fields = line.split_whitespace();
        fields.next() == Some("LISTEN") && fields.nth(2)
            .and_then(|field| field.rsplit_once(':'))
            .is_some_and(|(address, bound)| {
                bound == port && matches!(address, "127.0.0.1" | "0.0.0.0" | "*" | "[::]")
            })
    })
}

#[test]
fn fast_viewer_route_requires_the_configured_local_listener() {
    assert!(local_listener(b"LISTEN 0 32 127.0.0.1:5901 0.0.0.0:*", 5901));
    assert!(local_listener(b"LISTEN 0 32 0.0.0.0:3389 0.0.0.0:*", 3389));
    assert!(!local_listener(b"LISTEN 0 32 192.0.2.1:3389 0.0.0.0:*", 3389));
    assert!(!local_listener(b"LISTEN 0 32 127.0.0.1:5902 0.0.0.0:*", 5901));
    assert!(local_listener(b"LISTEN 0 32 *:3389 *:*", 3389));
    assert!(!local_listener(b"ss unavailable", 5901));
}

pub(crate) fn scan(
    host: &crate::config::SshRemoteHost,
    timeout: Duration,
) -> Result<ServiceInventoryReport, String> {
    scan_inventory(host, timeout, false)
}

pub(crate) fn scan_for_display(
    host: &crate::config::SshRemoteHost,
    timeout: Duration,
) -> Result<ServiceInventoryReport, String> {
    scan_inventory(host, timeout, true)
}

fn scan_inventory(
    host: &crate::config::SshRemoteHost,
    timeout: Duration,
    allow_partial: bool,
) -> Result<ServiceInventoryReport, String> {
    let host = setup_ssh_host(host);
    let started = Instant::now();
    let step = |stage: &str, remote: &str, input: Option<&[u8]>, limit: Duration| {
        let remaining = timeout.saturating_sub(started.elapsed()).min(limit);
        if remaining.is_zero() {
            return Err("SSH scan timed out before inventory was completed.".into());
        }
        ssh(&host, remote, input, remaining).map_err(|error| format!("{stage}: {error}"))
    };
    let probe_limit = Duration::from_secs(15);
    let kernel = step("OS detection", "uname -s", None, probe_limit)?;
    let (inventory, input) = if output_is(&kernel, "Linux") {
        (linux_inventory_command(&host), Some(DETECTION_SCRIPT.replace("\r\n", "\n")))
    } else {
        let windows = step("Windows detection", &powershell(WINDOWS_PROBE), None, probe_limit)?;
        if !output_is(&windows, "SLD-Windows") {
            return Err(with_scan_output(
                "Unsupported or unidentified SSH host OS. Check the remote desktop service using the host's system tools.".into(),
                &windows.stdout,
                &windows.stderr,
            ));
        }
        (windows_inventory_command(), None)
    };
    let output = match step("Service inventory", &inventory, input.as_deref().map(str::as_bytes), timeout) {
        Ok(output) => output,
        Err(error) if allow_partial => {
            if let Some((reason, stdout)) = error.split_once(SCAN_OUTPUT_SEPARATOR)
                .and_then(|(reason, output)| output.strip_prefix("Standard output\n").map(|stdout| (reason, stdout)))
            {
                let stdout = stdout.split("\n\nStandard error").next().unwrap_or_default();
                if let Ok(report) = parse_inventory_for_display(stdout) {
                    return Ok(incomplete_report(report, reason.to_owned()));
                }
            }
            return Err(error);
        }
        Err(error) => return Err(error),
    };
    let failure = (!output.status.success()).then(|| format!("SSH inventory exited with status {}.", output.status));
    if let Some(error) = failure.as_ref().filter(|_| !allow_partial) {
        return Err(with_scan_output(error.clone(), &output.stdout, &output.stderr));
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let parsed = if allow_partial { parse_inventory_for_display(&raw) } else { parse_inventory(&raw) };
    let mut report = parsed.map_err(|error| {
        let error = failure.clone().unwrap_or(error);
        with_scan_output(error, &output.stdout, &output.stderr)
    })?;
    if let Some(error) = failure {
        report = incomplete_report(report, error);
    }
    Ok(report)
}

fn incomplete_report(mut report: ServiceInventoryReport, reason: String) -> ServiceInventoryReport {
    report.scan_issue = Some(reason);
    report.package_scan_complete = None;
    report.rdp.listener_scan_complete = false;
    report.vnc.listener_scan_complete = false;
    report
}

fn with_scan_output(mut error: String, stdout: &[u8], stderr: &[u8]) -> String {
    error.push_str(SCAN_OUTPUT_SEPARATOR);
    let mut captured = false;
    for (name, bytes) in [("Standard output", stdout), ("Standard error", stderr)] {
        let limit = 8192;
        let tail = &bytes[bytes.len().saturating_sub(limit)..];
        let text = String::from_utf8_lossy(tail);
        let text: String = text.chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .collect();
        if !text.trim().is_empty() {
            if captured {
                error.push_str("\n\n");
            }
            error.push_str(name);
            if bytes.len() > limit {
                error.push_str(" (tail)");
            }
            error.push('\n');
            error.push_str(text.trim_end());
            captured = true;
        }
    }
    if !captured {
        error.push_str("SSH returned no output.");
    }
    error
}

fn windows_inventory_command() -> String {
    // The default Windows OpenSSH shell has a shorter limit than CreateProcess.
    let script = WINDOWS_INVENTORY.lines().map(str::trim_start).collect::<Vec<_>>().join("\n");
    powershell(&script)
}

fn linux_inventory_command(host: &crate::config::SshRemoteHost) -> String {
    let rdp_port = host.rdp.as_ref().map_or(0, |profile| profile.port);
    let vnc_port = host.vnc.as_ref().map_or(0, |profile| profile.port);
    format!("sh -s -- {rdp_port} {vnc_port}")
}

fn ssh(host: &crate::config::SshRemoteHost, remote: &str, input: Option<&[u8]>, timeout: Duration) -> Result<Output, String> {
    let connect_timeout = timeout.as_secs().clamp(1, 12);
    let command = crate::remote::build_ssh_command_with_connect_timeout(host, remote, connect_timeout);
    let mut partial = (Vec::new(), Vec::new());
    let output = crate::remote::ssh_probe_output_with_diagnostics(host, command, timeout, input, &mut partial)
        .map_err(|error| {
            let error = if error.kind() == std::io::ErrorKind::TimedOut {
                format!("SSH scan timed out after {:.1} seconds.", timeout.as_secs_f64())
            } else {
                format!("SSH scan failed: {error}")
            };
            with_scan_output(error, &partial.0, &partial.1)
        })?;
    if output.status.code() == Some(255) {
        let detail = String::from_utf8_lossy(&output.stderr);
        if detail.contains("Permission denied") {
            return Err(with_scan_output(
                format!("SSH setup authentication failed. {SSH_SETUP_AUTH_GUIDANCE}"),
                &output.stdout,
                &output.stderr,
            ));
        }
        return Err(with_scan_output("SSH scan failed.".into(), &output.stdout, &output.stderr));
    }
    Ok(output)
}

fn output_is(output: &Output, expected: &str) -> bool {
    output.status.success()
        && std::str::from_utf8(&output.stdout).is_ok_and(|value| value.trim() == expected)
}

pub(super) fn powershell(script: &str) -> String {
    let bytes = script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
    format!("powershell.exe -NoProfile -NonInteractive -EncodedCommand {}", STANDARD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_scan_budget_stops_before_launching_ssh() {
        let host = serde_json::from_str(r#"{"id":"fixture","name":"Fixture","host":"example.invalid"}"#)
            .unwrap();
        assert_eq!(
            scan(&host, Duration::ZERO).unwrap_err(),
            "SSH scan timed out before inventory was completed."
        );
    }

    #[test]
    fn windows_inventory_fits_the_default_cmd_shell() {
        let command = windows_inventory_command();
        assert!(command.len() < 8000);
        let payload = STANDARD.decode(command.split_whitespace().last().unwrap()).unwrap();
        let units = payload.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect::<Vec<_>>();
        assert!(String::from_utf16(&units).unwrap().lines().eq(WINDOWS_INVENTORY.lines().map(str::trim_start)));
    }

    #[test]
    fn windows_vnc_scan_ignores_ui_helper_and_avoids_aggregated_running_state() {
        assert!(!WINDOWS_INVENTORY.contains("vncserverui"));
        assert!(WINDOWS_INVENTORY.contains("if ($vnc.Count -eq 1) {"));
        assert!(WINDOWS_INVENTORY.contains("Flag vnc unit_active ($vnc[0].Status -eq 'Running')"));
        assert!(!WINDOWS_INVENTORY.contains("$vnc.Status -contains 'Running'"));
    }

    #[test]
    fn linux_inventory_receives_both_profile_ports() {
        let host = serde_json::from_str(
            r#"{"id":"fixture","name":"Fixture","host":"example.invalid","rdp":{"port":3391},"vnc":{"port":5999}}"#,
        ).unwrap();
        assert_eq!(linux_inventory_command(&host), "sh -s -- 3391 5999");
    }

    #[test]
    fn listener_detection_keeps_read_only_fallbacks() {
        assert!(DETECTION_SCRIPT.contains("if command -v ss"));
        assert!(DETECTION_SCRIPT.contains("listener_rows=$(netstat -ltnp 2>/dev/null)"));
        assert!(DETECTION_SCRIPT.contains("/proc/net/tcp /proc/net/tcp6"));
    }

    #[test]
    fn xrdp_inventory_reports_the_optional_session_manager_unit_separately() {
        assert!(DETECTION_SCRIPT.contains("field host xrdp_sesman_unit_present"));
        assert!(DETECTION_SCRIPT.contains("field host xrdp_sesman_unit_active"));
        assert!(DETECTION_SCRIPT.contains("field host xrdp_sesman_unit_enabled"));
        assert!(DETECTION_SCRIPT.contains("systemctl show -p LoadState -p ActiveState -p UnitFileState xrdp-sesman.service"));
    }

    #[test]
    fn vnc_setup_preflight_counts_release_specific_user_config_files() {
        for path in [
            "$HOME/.vnc/tigervnc.conf",
            "$HOME/.vnc/config",
            "$HOME/.config/tigervnc/config.pl",
            "$HOME/.config/tigervnc/config",
        ] {
            assert!(DETECTION_SCRIPT.contains(path));
        }
    }

    #[test]
    fn vnc_password_inventory_is_independent_of_systemd() {
        let password_status = DETECTION_SCRIPT
            .find("field host vnc_password_file_status \"$vnc_password_status\"")
            .unwrap();
        let systemd_vnc_inventory = DETECTION_SCRIPT
            .find("if [ \"$vnc_managed_profile\" -eq 1 ] && [ -d /run/systemd/system ]")
            .unwrap();
        assert!(password_status < systemd_vnc_inventory);
        assert!(DETECTION_SCRIPT.contains("alpine:3.24:apk)"));
        assert!(DETECTION_SCRIPT.contains("vnc_password_path=${HOME:-}/.config/tigervnc/passwd"));
    }

    #[test]
    fn alpine_vnc_scan_reports_only_verified_openrc_profile_facts() {
        assert!(DETECTION_SCRIPT.contains("os_version=$(os_field VERSION_ID)"));
        assert!(DETECTION_SCRIPT.contains("[ \"$os_id\" = alpine ] &&"));
        assert!(DETECTION_SCRIPT.contains("mapping_file=/etc/conf.d/vncserver"));
        assert!(DETECTION_SCRIPT.contains("stat -c '%u %a' \"$mapping_file\""));
        assert!(DETECTION_SCRIPT.contains("VNC_USER\"] == ssh_user && values[\"VNC_GROUP\"] == ssh_group"));
        assert!(DETECTION_SCRIPT.contains("a81962b8019e59fd667fb344989c5c38725e803bad43b2fdd977c29bd0b7d32dca1797cf0b6af5ba9071b0a1d7c9628a28b3fafd374ef8241e7e2401406401dc"));
        assert!(DETECTION_SCRIPT.contains("field host vnc_localhost_config confirmed"));
    }
}
