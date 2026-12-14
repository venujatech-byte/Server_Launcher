use super::{build_ssh_command, launcher_logs, shell_quote, ssh_probe_output_inner, Level, Run, Source, SshRemoteHost};
use std::collections::BTreeSet;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct RemoteListener {
    pub proto: String,
    pub port: u16,
    pub name: String,
    pub pid: Option<u32>,
    #[serde(default)]
    pub start_marker: Option<u64>,
    pub cmd: String,
    #[serde(default)]
    pub cpu_pct: Option<f32>,
    #[serde(default)]
    pub mem_mb: Option<f32>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct RemoteStoppedServer {
    pub name: String,
    pub port: u16,
    pub proto: String,
    pub last_pid: Option<u32>,
    pub cmd: String,
    pub start_cmd: String,
    #[serde(default)]
    pub cwd: String,
}

pub fn clean_service_name(name: &str) -> String {
    let lower = name.to_lowercase();
    if lower.contains("nginx") {
        "nginx".to_string()
    } else if lower.contains("apache") || lower.contains("httpd") {
        "apache2".to_string()
    } else if lower.contains("sshd") || lower == "ssh" {
        "sshd".to_string()
    } else if lower.contains("mysql") {
        "mysql".to_string()
    } else if lower.contains("mariadb") {
        "mariadb".to_string()
    } else if lower.contains("postgres") {
        "postgresql".to_string()
    } else if lower.contains("redis") {
        "redis-server".to_string()
    } else if lower.contains("docker") {
        "docker".to_string()
    } else if lower.contains("mongodb") || lower.contains("mongod") {
        "mongod".to_string()
    } else if lower.starts_with("port_") {
        String::new()
    } else {
        name.split_whitespace().next().unwrap_or("").trim().to_string()
    }
}

pub fn guess_remote_start_cmd(name: &str, port: u16) -> String {
    if let Some(unit) = remote_service_operand(name) {
        format!("sudo -n -- systemctl start -- {unit} || sudo -n -- service {unit} start")
    } else {
        match port {
            80 | 8080 => "sudo systemctl start nginx 2>/dev/null || sudo systemctl start apache2 2>/dev/null".to_string(),
            3000 => "npm start".to_string(),
            5173 => "npm run dev".to_string(),
            _ => format!("echo 'Please specify start command for port {}'", port),
        }
    }
}

pub fn build_remote_restart_cmd(listener: &RemoteListener, ssh_port: u16) -> Option<String> {
    let pid = listener.pid.filter(|&pid| pid > 1)?;
    let marker = listener.start_marker?;
    let name = listener.name.to_ascii_lowercase();
    if !listener.proto.eq_ignore_ascii_case("tcp")
        || matches!(listener.port, 22) || listener.port == ssh_port
        || name == "ssh" || name.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part == "sshd")
    {
        return None;
    }
    let unit = remote_service_operand(&listener.name)?;
    Some(format!(r#"set -f
if [ "$(systemctl show --property=MainPID --value -- {unit})" != "{pid}" ]; then
    echo '[launcher] Restart requires a systemd service whose main process owns this listener.' >&2
    exit 1
fi
if ! IFS= read -r stat < /proc/{pid}/stat; then
    exit 1
fi
set -- ${{stat##*) }}
if [ "${{20}}" != "{marker}" ]; then
    echo '[launcher] Process changed or exited. Scan again before restarting.' >&2
    exit 1
fi
sudo -n -- systemctl restart -- {unit}"#))
}

pub fn remote_service_operand(name: &str) -> Option<String> {
    let unit = clean_service_name(name);
    if unit.is_empty() || unit.starts_with('-')
        || !unit.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_.@-".contains(&byte))
    {
        return None;
    }
    Some(shell_quote(&unit))
}

pub fn build_remote_start_cmd(name: &str, port: u16, custom_cmd: Option<&str>, cwd: &str) -> String {
    if let Some(command) = custom_cmd.filter(|command| !command.trim().is_empty()) {
        let command = shell_quote(command);
        let message = shell_quote(&format!("[launcher] Launch requested for {name}."));
        let change_dir = match cwd {
            "" => String::new(),
            "~" => "cd -- \"$HOME\" || exit 1; ".into(),
            path => {
                let path = match path.strip_prefix("~/") {
                    Some(relative) => format!("\"$HOME\"/{}", shell_quote(relative)),
                    None if path.starts_with('/') => shell_quote(path),
                    None => shell_quote(&format!("./{path}")),
                };
                format!("cd -- {path} || exit 1; ")
            }
        };
        return format!("{change_dir}nohup sh -c {command} </dev/null >/dev/null 2>&1 & printf '%s\\n' {message}");
    }
    if let Some(unit) = remote_service_operand(name) {
        return format!("sudo -n -- systemctl start -- {unit}");
    }
    let message = shell_quote(&format!("[launcher] No start command configured for port {port}."));
    format!("printf '%s\\n' {message} >&2; exit 1")
}

/// Fetch listening ports and processes on the remote PC
pub fn fetch_remote_listeners(host: &SshRemoteHost, timeout_seconds: u32) -> Result<Vec<RemoteListener>, String> {
    // Run ss -tulpn or lsof or netstat on the remote host, plus ps for CPU & RAM metrics
    let remote_script = r#"
set -f
metrics=$(
ps -eo pid,%cpu,rss --no-headers 2>/dev/null | while read -r pid cpu rss; do
    marker=
    if { IFS= read -r stat < "/proc/$pid/stat"; } 2>/dev/null; then
        set -- ${stat##*) }
        marker=${20}
    fi
    printf '%s %s %s %s\n' "$pid" "$cpu" "$rss" "$marker"
done
)
if command -v ss >/dev/null 2>&1; then
    ss -tulpn -H || exit "$?"
elif command -v netstat >/dev/null 2>&1; then
    netstat -tulpn || exit "$?"
else
    echo "Port scan requires ss or netstat on the SSH host." >&2
    exit 127
fi
echo "---PS_METRICS---"
printf '%s\n' "$metrics"
"#;

    let cmd = build_ssh_command(host, remote_script);
    let timeout = std::time::Duration::from_secs(u64::from(timeout_seconds.clamp(5, 120)));
    let run = Run::remote(&cmd, Source::System, &host.id, Some(&host.name));
    let out = ssh_probe_output_inner(cmd, timeout, None, None, None, 4 * 1024 * 1024, false, false, Some(run), None, None)
        .map_err(|error| format!("SSH error: {error}"))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(if err.trim().is_empty() { "Failed to query remote ports".to_string() } else { err.trim().to_string() });
    }

    let listeners = parse_remote_listeners_str(&String::from_utf8_lossy(&out.stdout));
    launcher_logs::record_remote(Level::Debug, Source::System, &host.id, Some(&host.name), format!("SSH port scan: {} listeners", listeners.len()));
    Ok(listeners)
}

pub fn parse_remote_listeners_str(text: &str) -> Vec<RemoteListener> {
    let mut listeners = Vec::new();
    let mut seen_ports = BTreeSet::new();

    let mut net_lines = Vec::new();
    let mut ps_lines = Vec::new();
    let mut in_ps = false;

    for line in text.lines() {
        let line = line.trim();
        if line == "---PS_METRICS---" {
            in_ps = true;
            continue;
        }
        if in_ps {
            ps_lines.push(line);
        } else {
            net_lines.push(line);
        }
    }

    let mut metrics: std::collections::HashMap<u32, (f32, f32, Option<u64>)> = std::collections::HashMap::new();
    for line in ps_lines {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 3 {
            if let Ok(pid) = parts[0].parse::<u32>() {
                let cpu = parts[1].parse::<f32>().unwrap_or(0.0);
                let rss_kb = parts[2].parse::<f32>().unwrap_or(0.0);
                let mem_mb = (rss_kb / 1024.0 * 10.0).round() / 10.0;
                metrics.insert(pid, (cpu, mem_mb, parts.get(3).and_then(|marker| marker.parse().ok())));
            }
        }
    }

    for line in net_lines {
        if line.is_empty() || line.starts_with("Proto") || line.starts_with("Active") {
            continue;
        }

        // Parse ss -tulpn line e.g.:
        // tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:(("sshd",pid=850,fd=3))
        // tcp LISTEN 0 511 *:80 *:* users:(("nginx",pid=1234,fd=6))
        // udp UNCONN 0 0 0.0.0.0:5353 0.0.0.0:* users:(("avahi-daemon",pid=600,fd=12))
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }

        let proto = parts[0].to_uppercase();
        let addr_col = parts.iter().find(|p| p.contains(':') && !p.starts_with("users:"));

        if let Some(addr) = addr_col {
            let port_str = addr.rsplit(':').next().unwrap_or("");
            if let Ok(port) = port_str.parse::<u16>() {
                if seen_ports.contains(&port) {
                    continue;
                }
                seen_ports.insert(port);

                // Parse process name and PID from users:(("...",pid=...,...))
                let mut proc_name = "remote_process".to_string();
                let mut pid: Option<u32> = None;

                if let Some(user_part) = parts.iter().find(|p| p.contains("users:") || p.contains("pid=")) {
                    if let Some(start) = user_part.find('"') {
                        if let Some(end) = user_part[start + 1..].find('"') {
                            proc_name = user_part[start + 1..start + 1 + end].to_string();
                        }
                    }
                    if let Some(pid_idx) = user_part.find("pid=") {
                        let sub = &user_part[pid_idx + 4..];
                        let num_str: String = sub.chars().take_while(|c| c.is_ascii_digit()).collect();
                        if let Ok(p) = num_str.parse::<u32>() {
                            pid = Some(p);
                        }
                    }
                }

                if proc_name == "remote_process" {
                    // Fallback to port-based common name
                    proc_name = match port {
                        22 => "sshd".to_string(),
                        80 => "http / nginx".to_string(),
                        443 => "https".to_string(),
                        3000 => "node / app".to_string(),
                        5173 => "vite".to_string(),
                        5432 => "postgres".to_string(),
                        3306 => "mysql".to_string(),
                        6379 => "redis".to_string(),
                        8000 => "web server".to_string(),
                        8080 => "http-alt".to_string(),
                        27017 => "mongodb".to_string(),
                        _ => format!("port_{}", port),
                    };
                }

                let (cpu_pct, mem_mb, start_marker) = pid
                    .and_then(|p| metrics.get(&p).copied())
                    .map(|(c, m, marker)| (Some(c), Some(m), marker))
                    .unwrap_or((None, None, None));

                listeners.push(RemoteListener {
                    proto,
                    port,
                    name: proc_name,
                    pid,
                    start_marker,
                    cmd: format!("Listening on :{}", port),
                    cpu_pct,
                    mem_mb,
                });
            }
        }
    }

    listeners.sort_by_key(|l| l.port);
    listeners
}
