use super::model::{parse_inventory, ServiceInventoryReport};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{process::Output, time::Duration};

const WINDOWS_INVENTORY: &str = include_str!("scripts/detect.ps1");
const WINDOWS_PROBE: &str = "if ([Environment]::OSVersion.Platform -eq 'Win32NT') { 'SLD-Windows' }";

const DETECTION_SCRIPT: &str = include_str!("scripts/detect.sh");

pub(crate) fn scan(
    host: &crate::config::SshRemoteHost,
    timeout: Duration,
) -> Result<ServiceInventoryReport, String> {
    let mut host = host.clone();
    host.remote_cwd.clear();
    let probe_timeout = timeout.min(Duration::from_secs(5));
    let kernel = ssh(&host, "uname -s", probe_timeout)?;
    let inventory = if output_is(&kernel, "Linux") {
        format!("sh -c {}", crate::remote::shell_quote(DETECTION_SCRIPT))
    } else {
        let windows = ssh(&host, &powershell(WINDOWS_PROBE), probe_timeout)?;
        if !output_is(&windows, "SLD-Windows") {
            return Err("Unsupported or unidentified SSH host OS. Check the remote desktop service using the host's system tools.".into());
        }
        powershell(WINDOWS_INVENTORY)
    };
    let output = ssh(&host, &inventory, timeout)?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if error.is_empty() {
            format!("SSH inventory exited with status {:?}.", output.status.code())
        } else {
            format!("SSH inventory failed: {error}")
        });
    }
    let report = String::from_utf8_lossy(&output.stdout);
    parse_inventory(&report)
}

fn ssh(host: &crate::config::SshRemoteHost, remote: &str, timeout: Duration) -> Result<Output, String> {
    let command = crate::remote::build_ssh_command(host, remote);
    let output = crate::remote::ssh_probe_output(command, timeout)
        .map_err(|error| format!("SSH scan failed: {error}"))?;
    if output.status.code() == Some(255) {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!("SSH scan failed: {}", detail.trim()));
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
    fn windows_inventory_fits_the_default_cmd_shell() {
        let command = powershell(WINDOWS_INVENTORY);
        assert!(command.len() < 8000);
        let payload = STANDARD.decode(command.split_whitespace().last().unwrap()).unwrap();
        let units = payload.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect::<Vec<_>>();
        assert_eq!(String::from_utf16(&units).unwrap(), WINDOWS_INVENTORY);
    }

    #[test]
    fn listener_detection_keeps_read_only_fallbacks() {
        assert!(DETECTION_SCRIPT.contains("if command -v ss"));
        assert!(DETECTION_SCRIPT.contains("elif command -v netstat"));
        assert!(DETECTION_SCRIPT.contains("/proc/net/tcp /proc/net/tcp6"));
    }
}
