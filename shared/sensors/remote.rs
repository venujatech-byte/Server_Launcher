fn remote_windows_sensor_script(include_processes: bool, include_network_details: bool, include_gpu_engines: bool, include_ram_modules: bool, include_network_rates: bool, include_cpu_cores: bool, include_disk_rates: bool, include_thermals: bool) -> String {
    include_str!("../remote_windows_sensors.ps1")
        .replace("__COLLECT_NETWORK_DETAILS__", if include_network_details { "$true" } else { "$false" })
        .replace("__COLLECT_PROCESSES__", if include_processes { "$true" } else { "$false" })
        .replace("__COLLECT_GPU_ENGINES__", if include_gpu_engines { "$true" } else { "$false" })
        .replace("__COLLECT_RAM_MODULES__", if include_ram_modules { "$true" } else { "$false" })
        .replace("__COLLECT_NETWORK_RATES__", if include_network_rates { "$true" } else { "$false" })
        .replace("__COLLECT_CPU_CORES__", if include_cpu_cores { "$true" } else { "$false" })
        .replace("__COLLECT_DISK_RATES__", if include_disk_rates { "$true" } else { "$false" })
        .replace("__COLLECT_THERMALS__", if include_thermals { "$true" } else { "$false" })

}

// shortcut: cache Windows by endpoint; a non-Windows response evicts it, while transient SSH errors keep it.
fn known_windows_remote_hosts() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static HOSTS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    HOSTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

fn remote_sensor_host_key(host: &SshRemoteHost) -> String {
    format!("{}@{}:{}", host.user.trim(), host.host.trim(), host.port)
}

fn run_remote_sensor_script(
    host: &SshRemoteHost,
    remote_command: &str,
    script: &str,
) -> Result<std::process::Output, String> {
    let mut host = host.clone();
    host.remote_cwd.clear();
    let command = build_ssh_command(&host, remote_command);
    let script = script.replace("\r\n", "\n");
    crate::remote::ssh_probe_output_with_diagnostics(
        &host,
        command,
        Duration::from_secs(30),
        Some(script.as_bytes()),
        &mut (Vec::new(), Vec::new()),
    )
    .map_err(|error| format!("SSH sensor query failed: {error}"))
}

fn remote_windows_sensor_command() -> String {
    use base64::Engine as _;
    // Only the bootstrap travels in argv. Read the collector as UTF-8 from SSH stdin.
    let bootstrap = "[Console]::InputEncoding=[Text.Encoding]::UTF8; & ([ScriptBlock]::Create([Console]::In.ReadToEnd()))";
    let bytes: Vec<_> = bootstrap.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand {encoded}")
}

fn query_remote_windows_sensors(host: &SshRemoteHost, include_processes: bool, include_network_details: bool, include_gpu_engines: bool, include_ram_modules: bool, include_network_rates: bool, include_cpu_cores: bool, include_disk_rates: bool, include_thermals: bool) -> Result<Option<serde_json::Value>, String> {
    let script = remote_windows_sensor_script(
        include_processes,
        include_network_details,
        include_gpu_engines,
        include_ram_modules,
        include_network_rates,
        include_cpu_cores,
        include_disk_rates,
        include_thermals,
    );
    let out = run_remote_sensor_script(host, &remote_windows_sensor_command(), &script)?;
    if !out.status.success() {
        let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if remote_python_is_missing(&error) {
            return Ok(None);
        }
        return Err(if error.is_empty() { format!("Remote PowerShell exited with status {:?}", out.status.code()) } else { error });
    }

    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|error| format!("Failed to parse remote Windows sensor JSON: {error}"))?;
    if parsed["sensor_os"].as_str() == Some("not_windows") {
        return Ok(None);
    }
    Ok(Some(parsed))
}

fn remote_python_is_missing(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("command not found") || error.contains("not recognized as an internal or external command")
        || error.contains("not recognized as the name of a cmdlet") || error.contains("not recognized")
}

fn remote_sensor_command(include_processes: bool, include_process_network: bool, include_network_details: bool) -> String {
    format!("python3 - {} {} {}", if include_processes { "1" } else { "0" }, if include_processes && include_process_network { "1" } else { "0" }, if include_network_details { "1" } else { "0" })
}
