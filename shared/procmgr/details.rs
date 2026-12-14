use super::*;

#[derive(Debug, Clone, Default)]
pub struct ProcessDetails {
    pub pid: u32,
    pub name: String,
    pub state: String,
    pub ppid: Option<u32>,
    pub user: String,
    pub threads: usize,
    pub cmdline: String,
    pub exe_path: String,
    pub cwd: String,
    pub rss_bytes: u64,
    pub vsz_bytes: u64,
    pub nice: i32,
    pub cpu_usage: f32,
}

#[derive(Debug, Clone)]
pub struct MemoryMapEntry {
    pub address: String,
    pub perms: String,
    pub offset: String,
    pub dev: String,
    pub inode: String,
    pub pathname: String,
}

#[derive(Debug, Clone)]
pub struct OpenFileEntry {
    pub fd: String,
    pub path: String,
}

pub fn parse_memory_maps(raw: &str) -> Vec<MemoryMapEntry> {
    let mut entries = Vec::new();
    for line in raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 5 {
            let pathname = if parts.len() >= 6 {
                parts[5..].join(" ")
            } else {
                String::new()
            };
            entries.push(MemoryMapEntry {
                address: parts[0].to_string(),
                perms: parts[1].to_string(),
                offset: parts[2].to_string(),
                dev: parts[3].to_string(),
                inode: parts[4].to_string(),
                pathname,
            });
        }
    }
    entries
}

pub fn parse_open_files(raw: &str) -> Vec<OpenFileEntry> {
    let mut entries = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((fd_part, path_part)) = trimmed.split_once("->") {
            let last_token = fd_part.split_whitespace().last().unwrap_or(fd_part.trim());
            let fd = last_token.rsplit('/').next().unwrap_or(last_token).to_string();
            entries.push(OpenFileEntry {
                fd,
                path: path_part.trim().to_string(),
            });
        } else {
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            if parts.len() >= 2 {
                entries.push(OpenFileEntry {
                    fd: parts[0].to_string(),
                    path: parts[1..].join(" "),
                });
            }
        }
    }
    entries
}

pub fn fetch_local_process_details(pid: u32, default_name: &str, cpu_usage: f32, default_mem: u64) -> ProcessDetails {
    let mut details = ProcessDetails {
        pid,
        name: default_name.to_string(),
        state: "Running".to_string(),
        ppid: None,
        user: String::new(),
        threads: 1,
        cmdline: String::new(),
        exe_path: String::new(),
        cwd: String::new(),
        rss_bytes: default_mem,
        vsz_bytes: 0,
        nice: 0,
        cpu_usage,
    };

    #[cfg(unix)]
    {
        if let Ok(content) = std::fs::read_to_string(format!("/proc/{}/status", pid)) {
            for line in content.lines() {
                if let Some(val) = line.strip_prefix("Name:\t") {
                    if details.name.is_empty() || details.name == default_name {
                        details.name = val.trim().to_string();
                    }
                } else if let Some(val) = line.strip_prefix("State:\t") {
                    details.state = val.trim().to_string();
                } else if let Some(val) = line.strip_prefix("PPid:\t") {
                    details.ppid = val.trim().parse::<u32>().ok();
                } else if let Some(val) = line.strip_prefix("Uid:\t") {
                    let uids: Vec<&str> = val.split_whitespace().collect();
                    if let Some(first_uid) = uids.first() {
                        details.user = format!("UID {}", first_uid);
                    }
                } else if let Some(val) = line.strip_prefix("Threads:\t") {
                    details.threads = val.trim().parse::<usize>().unwrap_or(1);
                } else if let Some(val) = line.strip_prefix("VmRSS:\t") {
                    let parts: Vec<&str> = val.split_whitespace().collect();
                    if let Some(kb_str) = parts.first() {
                        if let Ok(kb) = kb_str.parse::<u64>() {
                            details.rss_bytes = kb * 1024;
                        }
                    }
                } else if let Some(val) = line.strip_prefix("VmSize:\t") {
                    let parts: Vec<&str> = val.split_whitespace().collect();
                    if let Some(kb_str) = parts.first() {
                        if let Ok(kb) = kb_str.parse::<u64>() {
                            details.vsz_bytes = kb * 1024;
                        }
                    }
                }
            }
        }

        if let Ok(bytes) = std::fs::read(format!("/proc/{}/cmdline", pid)) {
            let cmd = bytes.split(|&b| b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).to_string()).collect::<Vec<_>>().join(" ");
            if !cmd.is_empty() {
                details.cmdline = cmd;
            }
        }

        if let Ok(exe) = std::fs::read_link(format!("/proc/{}/exe", pid)) {
            details.exe_path = exe.to_string_lossy().to_string();
        }

        if let Ok(cwd) = std::fs::read_link(format!("/proc/{}/cwd", pid)) {
            details.cwd = cwd.to_string_lossy().to_string();
        }

        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{}/stat", pid)) {
            if let Some(idx) = stat.rfind(')') {
                let rest = &stat[idx + 1..];
                let fields: Vec<&str> = rest.split_whitespace().collect();
                if fields.len() > 16 {
                    if let Ok(nice_val) = fields[16].parse::<i32>() {
                        details.nice = nice_val;
                    }
                }
            }
        }
    }

    if details.cmdline.is_empty() {
        details.cmdline = details.name.clone();
    }
    details
}

pub fn fetch_remote_process_details(host: &SshRemoteHost, pid: u32, default_name: &str, cpu_usage: f32, default_mem: u64) -> Result<ProcessDetails, String> {
    let script = format!(
        r#"python3 -c "
import os, json
pid = {pid}
res = {{'pid': pid, 'name': '{name}', 'state': 'Running', 'ppid': None, 'user': '', 'threads': 1, 'cmdline': '', 'exe': '', 'cwd': '', 'rss': {mem}, 'vsz': 0, 'nice': 0}}
try:
    with open(f'/proc/{{pid}}/status') as f:
        for line in f:
            if line.startswith('Name:'): res['name'] = line.split(':', 1)[1].strip()
            elif line.startswith('State:'): res['state'] = line.split(':', 1)[1].strip()
            elif line.startswith('PPid:'): res['ppid'] = int(line.split(':', 1)[1].strip())
            elif line.startswith('Uid:'): res['user'] = 'UID ' + line.split(':', 1)[1].split()[0]
            elif line.startswith('Threads:'): res['threads'] = int(line.split(':', 1)[1].strip())
            elif line.startswith('VmRSS:'): res['rss'] = int(line.split(':', 1)[1].split()[0]) * 1024
            elif line.startswith('VmSize:'): res['vsz'] = int(line.split(':', 1)[1].split()[0]) * 1024
except: pass
try:
    with open(f'/proc/{{pid}}/cmdline', 'rb') as f:
        parts = [p.decode('utf-8', errors='ignore') for p in f.read().split(b'\x00') if p]
        if parts: res['cmdline'] = ' '.join(parts)
except: pass
try: res['exe'] = os.readlink(f'/proc/{{pid}}/exe')
except: pass
try: res['cwd'] = os.readlink(f'/proc/{{pid}}/cwd')
except: pass
try:
    with open(f'/proc/{{pid}}/stat') as f:
        r = f.read()
        idx = r.rfind(')')
        if idx != -1:
            flds = r[idx+1:].split()
            if len(flds) > 16: res['nice'] = int(flds[16])
except: pass
print(json.dumps(res))
""#,
        pid = pid,
        name = default_name.replace('\'', ""),
        mem = default_mem
    );

    let mut cmd = build_ssh_command(host, &script);
    let out = cmd.output().map_err(|e| format!("SSH command failed: {}", e))?;
    if !out.status.success() {
        return Ok(ProcessDetails {
            pid,
            name: default_name.to_string(),
            state: "Unknown".to_string(),
            ppid: None,
            user: String::new(),
            threads: 1,
            cmdline: default_name.to_string(),
            exe_path: String::new(),
            cwd: String::new(),
            rss_bytes: default_mem,
            vsz_bytes: 0,
            nice: 0,
            cpu_usage,
        });
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(stdout.trim()) {
        Ok(ProcessDetails {
            pid,
            name: v["name"].as_str().unwrap_or(default_name).to_string(),
            state: v["state"].as_str().unwrap_or("Running").to_string(),
            ppid: v["ppid"].as_u64().map(|p| p as u32),
            user: v["user"].as_str().unwrap_or("").to_string(),
            threads: v["threads"].as_u64().unwrap_or(1) as usize,
            cmdline: v["cmdline"].as_str().unwrap_or(default_name).to_string(),
            exe_path: v["exe"].as_str().unwrap_or("").to_string(),
            cwd: v["cwd"].as_str().unwrap_or("").to_string(),
            rss_bytes: v["rss"].as_u64().unwrap_or(default_mem),
            vsz_bytes: v["vsz"].as_u64().unwrap_or(0),
            nice: v["nice"].as_i64().unwrap_or(0) as i32,
            cpu_usage,
        })
    } else {
        Ok(ProcessDetails {
            pid,
            name: default_name.to_string(),
            state: "Running".to_string(),
            ppid: None,
            user: String::new(),
            threads: 1,
            cmdline: default_name.to_string(),
            exe_path: String::new(),
            cwd: String::new(),
            rss_bytes: default_mem,
            vsz_bytes: 0,
            nice: 0,
            cpu_usage,
        })
    }
}

pub fn fetch_local_memory_maps(pid: u32) -> Result<Vec<MemoryMapEntry>, String> {
    match std::fs::read_to_string(format!("/proc/{}/maps", pid)) {
        Ok(content) => Ok(parse_memory_maps(&content)),
        Err(e) => {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                Err(format!("Permission denied reading /proc/{}/maps. Process is owned by another user or root.", pid))
            } else if e.kind() == std::io::ErrorKind::NotFound {
                Err(format!("Process PID {} no longer exists.", pid))
            } else {
                Err(format!("Failed to read /proc/{}/maps: {}", pid, e))
            }
        }
    }
}

pub fn fetch_remote_memory_maps(host: &SshRemoteHost, pid: u32) -> Result<Vec<MemoryMapEntry>, String> {
    let script = format!("cat /proc/{}/maps 2>&1", pid);
    let mut cmd = build_ssh_command(host, &script);
    let out = cmd.output().map_err(|e| format!("SSH command error: {}", e))?;
    let content = String::from_utf8_lossy(&out.stdout);
    if content.contains("Permission denied") {
        return Err(format!("Permission denied reading /proc/{}/maps on remote host. Process is owned by another user or root.", pid));
    }
    if content.contains("No such file or directory") {
        return Err(format!("Process PID {} no longer exists on remote host.", pid));
    }
    Ok(parse_memory_maps(&content))
}

pub fn fetch_local_open_files(pid: u32) -> Result<Vec<OpenFileEntry>, String> {
    let mut entries = Vec::new();
    let fd_dir = format!("/proc/{}/fd", pid);
    match std::fs::read_dir(&fd_dir) {
        Ok(rd) => {
            for entry in rd.flatten() {
                let fd = entry.file_name().to_string_lossy().to_string();
                let path = std::fs::read_link(entry.path())
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|_| "Unknown".to_string());
                entries.push(OpenFileEntry { fd, path });
            }
            entries.sort_by(|a, b| a.fd.parse::<u32>().unwrap_or(0).cmp(&b.fd.parse::<u32>().unwrap_or(0)));
            Ok(entries)
        }
        Err(e) => {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                Err(format!("Permission denied reading /proc/{}/fd. Process is owned by another user or root.", pid))
            } else if e.kind() == std::io::ErrorKind::NotFound {
                Err(format!("Process PID {} no longer exists.", pid))
            } else {
                Err(format!("Failed to read /proc/{}/fd: {}", pid, e))
            }
        }
    }
}

pub fn fetch_remote_open_files(host: &SshRemoteHost, pid: u32) -> Result<Vec<OpenFileEntry>, String> {
    let script = format!("ls -l /proc/{}/fd 2>&1", pid);
    let mut cmd = build_ssh_command(host, &script);
    let out = cmd.output().map_err(|e| format!("SSH command error: {}", e))?;
    let content = String::from_utf8_lossy(&out.stdout);
    if content.contains("Permission denied") {
        return Err(format!("Permission denied reading /proc/{}/fd on remote host. Process is owned by another user or root.", pid));
    }
    if content.contains("No such file or directory") {
        return Err(format!("Process PID {} no longer exists on remote host.", pid));
    }
    Ok(parse_open_files(&content))
}
