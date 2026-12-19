//! Verify local socket ownership rules and the engine container mode.

use crate::docker::*;
use std::{process::{Command, Output}, sync::atomic::AtomicBool, time::Duration};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProbeFailure {
    CliMissing,
    OutputLimit,
    PermissionDenied(String),
    DaemonUnavailable(String),
    CommandFailed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct EngineCapabilities {
    pub target: EngineTarget,
    pub context_name: String,
    pub docker_version: String,
    pub os: String,
    pub architecture: String,
    pub rootless: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LocalEngineDiscovery {
    Online(EngineCapabilities),
    Unavailable(ProbeFailure),
    Blocked(String),
}

pub fn classify_probe_failure(message: &str) -> ProbeFailure {
    let lower = message.to_ascii_lowercase();
    if lower.contains("permission denied") || lower.contains("access is denied") {
        ProbeFailure::PermissionDenied(message.into())
    } else if lower.contains("cannot connect")
        || lower.contains("connection refused")
        || lower.contains("is the docker daemon running")
        || lower.contains("error during connect")
    {
        ProbeFailure::DaemonUnavailable(message.into())
    } else {
        ProbeFailure::CommandFailed(message.into())
    }
}

pub(in crate::docker) fn output_text(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.trim().is_empty() {
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    } else {
        stderr.trim().to_owned()
    }
}

pub(in crate::docker) fn run_probe(command: Command, cancel: &AtomicBool) -> Result<Vec<u8>, ProbeFailure> {
    run_probe_with_budget(command, Duration::from_secs(12), Some(cancel))
}

pub(in crate::docker) fn probe_budget(operation: &str, args: &[&str]) -> Duration {
    Duration::from_secs(match (operation, args.first().copied()) {
        ("info" | "version", _) => 12,
        ("ps" | "images" | "inspect", _) | (_, Some("ls" | "inspect")) => 30,
        _ => 20,
    })
}

pub(in crate::docker) fn run_probe_with_budget(command: Command, budget: Duration, cancel: Option<&AtomicBool>) -> Result<Vec<u8>, ProbeFailure> {
    let output = crate::docker::transport::capture::output(command, budget, cancel, None)
        .map_err(local_capture_failure)?;
    if !output.status.success() {
        return Err(classify_probe_failure(&output_text(&output)));
    }
    Ok(output.stdout)
}

pub(in crate::docker) fn local_capture_failure(error: std::io::Error) -> ProbeFailure {
    match error.kind() {
        std::io::ErrorKind::NotFound => ProbeFailure::CliMissing,
        std::io::ErrorKind::FileTooLarge => ProbeFailure::OutputLimit,
        std::io::ErrorKind::TimedOut => ProbeFailure::CommandFailed("Docker exceeded the local read deadline.".into()),
        _ => classify_probe_failure(&error.to_string()),
    }
}

pub(in crate::docker) const OUTPUT_LIMIT_MESSAGE: &str =
    "Docker returned more inventory data than the launcher can capture. Narrow the inventory or use the CLI for this read.";

pub(in crate::docker) fn parse_json_output(bytes: &[u8]) -> Result<serde_json::Value, ProbeFailure> {
    serde_json::from_slice(bytes)
        .map_err(|error| ProbeFailure::CommandFailed(format!("Invalid Docker JSON: {error}")))
}

fn is_local_engine_endpoint(endpoint: &str) -> bool {
    let prefix = if cfg!(windows) {
        "npipe:////./pipe/"
    } else {
        "unix:///"
    };
    endpoint
        .strip_prefix(prefix)
        .is_some_and(|path| !path.is_empty() && !path.contains(['\n', '\r', '\0']))
}

pub(in crate::docker) fn windows_desktop_context(name: &str, endpoint: &str) -> bool {
    let pipe = match name {
        "default" => "npipe:////./pipe/docker_engine",
        "desktop-linux" => "npipe:////./pipe/dockerDesktopLinuxEngine",
        "desktop-windows" => "npipe:////./pipe/dockerDesktopWindowsEngine",
        _ => return false,
    };
    endpoint.eq_ignore_ascii_case(pipe)
}

pub(in crate::docker) fn engine_block_reason(os_type: &str) -> Option<&'static str> {
    match os_type {
        "linux" => None,
        "windows" => Some("Docker is using Windows containers. In the Docker Desktop tray menu, choose Switch to Linux containers, then refresh. Windows containers require Windows 10 or 11 Pro or Enterprise."),
        _ => Some("The engine did not report a supported Linux container mode."),
    }
}

#[cfg(windows)]
fn is_windows_server(cancel: &AtomicBool) -> bool {
    let mut command = Command::new("reg.exe");
    command.stdin(std::process::Stdio::null()).args([
        "query",
        r"HKLM\SYSTEM\CurrentControlSet\Control\ProductOptions",
        "/v",
        "ProductType",
    ]);
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    run_probe(command, cancel).is_ok_and(|output| {
        String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| line.split_whitespace().last())
            .any(|value| matches!(value, "ServerNT" | "LanmanNT"))
    })
}

pub(in crate::docker) fn discover_local_engine(access: sudo::Access, cancel: &AtomicBool) -> LocalEngineDiscovery {
    #[cfg(windows)]
    if is_windows_server(cancel) {
        let mut version = command::docker_cli();
        version.stdin(std::process::Stdio::null()).arg("--version");
        if matches!(run_probe(version, cancel), Err(ProbeFailure::CliMissing)) {
            return LocalEngineDiscovery::Unavailable(ProbeFailure::CliMissing);
        }
        return LocalEngineDiscovery::Blocked(
            "Docker Desktop is unsupported on Windows Server. Select a saved Linux SSH host."
                .into(),
        );
    }

    let mut inspect = command::docker_cli();
    inspect.stdin(std::process::Stdio::null()).args(["context", "inspect", "--format", "{{json .}}"]);
    for name in CLEARED_DOCKER_ENV {
        inspect.env_remove(name);
    }
    let context = match run_probe(inspect, cancel).and_then(|bytes| parse_json_output(&bytes)) {
        Ok(value) => value,
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    };
    let context_name = match context["Name"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
    {
        Some(name) => name,
        None => {
            return LocalEngineDiscovery::Unavailable(ProbeFailure::CommandFailed(
                "The active Docker context did not report a name.".into(),
            ));
        }
    };
    let endpoint = context["Endpoints"]["docker"]["Host"]
        .as_str()
        .unwrap_or_default();
    if cfg!(windows) && !windows_desktop_context(context_name, endpoint) {
        return LocalEngineDiscovery::Blocked(
            "The active context does not point to a supported Docker Desktop engine. Select a local Docker Desktop context, then refresh.".into(),
        );
    }
    if !is_local_engine_endpoint(endpoint) {
        return LocalEngineDiscovery::Blocked(
            "The active Docker context does not point to a local socket. Select a local Docker context.".into(),
        );
    }
    let target = EngineTarget {
        option: "--host",
        context: endpoint.to_owned(),
        access,
    };

    let budget = if target.access == sudo::Access::Polkit { Duration::from_secs(60) } else { Duration::from_secs(12) };
    let info = match run_probe_with_budget(
        DockerCommand::new(&target, "info")
            .arg("--format")
            .arg(ssh_engine::STATUS_FORMAT)
            .to_command(),
        budget, Some(cancel),
    )
    .and_then(|bytes| parse_json_output(&bytes))
    {
        Ok(value) => value,
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    };

    if let Some(reason) = engine_block_reason(info["OSType"].as_str().unwrap_or_default()) {
        return LocalEngineDiscovery::Blocked(reason.into());
    }

    LocalEngineDiscovery::Online(EngineCapabilities {
        target,
        context_name: context_name.to_owned(),
        docker_version: info["ServerVersion"]
            .as_str()
            .unwrap_or("unknown")
            .to_owned(),
        os: info["OSType"].as_str().unwrap_or("unknown").to_owned(),
        architecture: info["Architecture"].as_str().unwrap_or("unknown").to_owned(),
        rootless: info["SecurityOptions"].as_array().map(|options| {
            options
                .iter()
                .filter_map(serde_json::Value::as_str)
                .any(|value| value.contains("rootless"))
        }),
    })
}
