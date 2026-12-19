use crate::config::SshRemoteHost;
use crate::remote::build_ssh_command;
use std::io::Write;
use std::process::{Command, Stdio};

mod details;
pub use details::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{
    force_stop as force_stop_windows_process, graceful_stop as graceful_stop_windows_process,
    start_marker as windows_process_start_marker,
};

pub fn set_local_priority(pid: u32, nice: i32, expected_start: Option<u64>) -> Result<(), String> {
    verify_local_process(pid, expected_start)?;
    let out = Command::new("renice")
        .args(["-n", &nice.to_string(), "-p", &pid.to_string()])
        .output();

    match out {
        Ok(o) if o.status.success() => Ok(()),
        _ => {
            verify_local_process(pid, expected_start)?;
            let sudo_out = Command::new("sudo")
                .args(["-n", "renice", "-n", &nice.to_string(), "-p", &pid.to_string()])
                .output();
            match sudo_out {
                Ok(s) if s.status.success() => Ok(()),
                Ok(s) => Err(String::from_utf8_lossy(&s.stderr).to_string()),
                Err(e) => Err(e.to_string()),
            }
        }
    }
}

pub fn set_remote_priority(host: &SshRemoteHost, pid: u32, nice: i32, expected_start: Option<u64>) -> Result<(), String> {
    let command = guarded_remote_process_command(pid, expected_start, &format!("renice -n {} -p {}", nice, pid))?;
    run_remote_process_command(host, &command)
}

pub fn get_local_affinity(pid: u32) -> Result<Vec<usize>, String> {
    let out = Command::new("taskset")
        .args(["-c", "-p", &pid.to_string()])
        .output()
        .map_err(|e| format!("Failed to run taskset: {}", e))?;

    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_affinity_list(&stdout)
}

pub fn get_remote_affinity(host: &SshRemoteHost, pid: u32) -> Result<Vec<usize>, String> {
    let script = format!("taskset -c -p {} 2>/dev/null", pid);
    let mut cmd = build_ssh_command(host, &script);
    let out = cmd.output().map_err(|e| format!("SSH command error: {}", e))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_affinity_list(&stdout)
}

fn parse_affinity_list(stdout: &str) -> Result<Vec<usize>, String> {
    if let Some(list_part) = stdout.split(':').nth(1) {
        let mut cores = Vec::new();
        for item in list_part.trim().split(',') {
            let item = item.trim();
            if let Some((start_s, end_s)) = item.split_once('-') {
                if let (Ok(s), Ok(e)) = (start_s.trim().parse::<usize>(), end_s.trim().parse::<usize>()) {
                    for c in s..=e {
                        cores.push(c);
                    }
                }
            } else if let Ok(c) = item.parse::<usize>() {
                cores.push(c);
            }
        }
        cores.sort_unstable();
        cores.dedup();
        Ok(cores)
    } else {
        Err("Unable to parse taskset output".to_string())
    }
}

pub fn set_local_affinity(pid: u32, cores: &[usize], expected_start: Option<u64>) -> Result<(), String> {
    verify_local_process(pid, expected_start)?;
    if cores.is_empty() {
        return Err("Cannot set empty CPU affinity".to_string());
    }
    let list_str = cores.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",");
    let out = Command::new("taskset")
        .args(["-c", "-p", &list_str, &pid.to_string()])
        .output();

    match out {
        Ok(o) if o.status.success() => Ok(()),
        _ => {
            verify_local_process(pid, expected_start)?;
            let sudo_out = Command::new("sudo")
                .args(["-n", "taskset", "-c", "-p", &list_str, &pid.to_string()])
                .output();
            match sudo_out {
                Ok(s) if s.status.success() => Ok(()),
                Ok(s) => Err(String::from_utf8_lossy(&s.stderr).to_string()),
                Err(e) => Err(e.to_string()),
            }
        }
    }
}

pub fn set_remote_affinity(host: &SshRemoteHost, pid: u32, cores: &[usize], expected_start: Option<u64>) -> Result<(), String> {
    if cores.is_empty() {
        return Err("Cannot set empty CPU affinity".to_string());
    }
    let list = cores.iter().map(|core| core.to_string()).collect::<Vec<_>>().join(",");
    let command = guarded_remote_process_command(pid, expected_start, &format!("taskset -c -p {} {}", list, pid))?;
    run_remote_process_command(host, &command)
}

// shortcut: renice/taskset setters only take numeric PIDs; keep identity checks until handle-based setters exist.
#[cfg(target_os = "linux")]
fn verify_local_process(pid: u32, expected_start: Option<u64>) -> Result<(), String> {
    let expected = expected_start.ok_or("Process identity is unavailable; refresh the list")?;
    let actual = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()
        .and_then(|stat| crate::sensors::parse_proc_start_marker(&stat));
    if actual == Some(expected) { Ok(()) } else { Err("Process changed or exited; refresh the list".into()) }
}

#[cfg(not(target_os = "linux"))]
fn verify_local_process(_pid: u32, _expected_start: Option<u64>) -> Result<(), String> {
    Err("Process scheduling controls are unavailable on this platform".into())
}

fn guarded_remote_process_command(pid: u32, expected_start: Option<u64>, command: &str) -> Result<String, String> {
    let expected = expected_start.ok_or("Process identity is unavailable; refresh the list")?;
    let script = r#"import os, sys
pid, expected = map(int, sys.argv[1:3])
with open('/proc/%d/stat' % pid) as f:
    actual = int(f.read().rsplit(')', 1)[1].split()[19])
if actual != expected:
    sys.exit('Process changed or exited; refresh the list')
os.execvp(sys.argv[3], sys.argv[3:])
"#;
    Ok(format!("python3 -c {} {} {} {}", crate::remote::shell_quote(script), pid, expected, command))
}

#[cfg(target_os = "linux")]
pub fn send_local_signal(pid: u32, sig: &str, expected_start: Option<u64>) -> Result<(), String> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let signal = match sig {
        "STOP" => libc::SIGSTOP,
        "CONT" => libc::SIGCONT,
        "TERM" => libc::SIGTERM,
        "KILL" => libc::SIGKILL,
        _ => return Err("Unsupported process signal".to_string()),
    };
    let expected = expected_start.ok_or("Process identity is unavailable; refresh the list")?;
    let raw_fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if raw_fd < 0 {
        return Err(format!("Cannot open process handle: {}", std::io::Error::last_os_error()));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd as i32) };
    let actual = std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok().and_then(|stat| crate::sensors::parse_proc_start_marker(&stat));
    if actual != Some(expected) {
        return Err("Process changed or exited; refresh the list".to_string());
    }
    let result = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, fd.as_raw_fd(), signal, std::ptr::null::<libc::siginfo_t>(), 0) };
    if result == 0 { return Ok(()); }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() != Some(libc::EPERM) {
        return Err(format!("Cannot send signal: {error}"));
    }
    let script = r#"import os, signal, sys
pid, expected, sig = map(int, sys.argv[1:])
fd = os.pidfd_open(pid)
with open('/proc/%d/stat' % pid) as f:
    actual = int(f.read().rsplit(')', 1)[1].split()[19])
if actual != expected:
    sys.exit('Process changed or exited; refresh the list')
signal.pidfd_send_signal(fd, sig)
"#;
    let output = Command::new("sudo")
        .args(["-n", "python3", "-c", script, &pid.to_string(), &expected.to_string(), &signal.to_string()])
        .output().map_err(|error| format!("Cannot request elevated signal: {error}"))?;
    if output.status.success() { Ok(()) } else {
        let detail = String::from_utf8_lossy(&output.stderr);
        Err(format!("Cannot send signal with elevation: {}", detail.trim()))
    }
}

#[cfg(not(target_os = "linux"))]
pub fn send_local_signal(pid: u32, sig: &str, _expected_start: Option<u64>) -> Result<(), String> {
    let out = Command::new("kill").args([&format!("-{}", sig), &pid.to_string()]).output();
    match out {
        Ok(o) if o.status.success() => Ok(()),
        _ => {
            let sudo_out = Command::new("sudo").args(["-n", "kill", &format!("-{}", sig), &pid.to_string()]).output();
            match sudo_out {
                Ok(s) if s.status.success() => Ok(()),
                Ok(s) => Err(String::from_utf8_lossy(&s.stderr).to_string()),
                Err(e) => Err(e.to_string()),
            }
        }
    }
}

pub fn send_remote_signal(host: &SshRemoteHost, pid: u32, sig: &str, expected_start: Option<u64>) -> Result<(), String> {
    if !valid_process_signal(sig) { return Err("Unsupported process signal".to_string()); }
    if matches!(sig, "TERM" | "KILL") {
        if let Some(expected) = expected_start {
            match run_remote_windows_process_command(host, &remote_windows_signal_command(pid, sig, expected)) {
                Ok(()) => return Ok(()),
                Err(error) if remote_powershell_missing(&error) => {},
                Err(error) => return Err(error),
            }
        }
    }
    let command = remote_signal_command(pid, sig, expected_start)?;
    run_remote_process_command(host, &command)
}

fn run_remote_windows_process_command(host: &SshRemoteHost, command: &str) -> Result<(), String> {
    let mut host = host.clone();
    host.remote_cwd.clear();
    let mut cmd = build_ssh_command(&host, command);
    let out = cmd.output().map_err(|error| format!("SSH command failed: {error}"))?;
    if out.status.success() { return Ok(()); }
    let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if error.is_empty() { "Remote PowerShell process action failed".into() } else { error })
}

fn remote_windows_signal_command(pid: u32, sig: &str, expected_start: u64) -> String {
    use base64::Engine;
    let force = if sig == "KILL" { " -Force" } else { "" };
    let script = format!("$ErrorActionPreference='Stop'; try {{ if ($env:OS -ne 'Windows_NT') {{ throw 'not Windows' }}; $p=Get-Process -Id {pid}; if ([int64]$p.StartTime.ToUniversalTime().ToFileTimeUtc() -ne [int64]{expected_start}) {{ throw 'Process changed or exited; refresh the list' }}; Stop-Process -Id {pid}{force} }} catch {{ [Console]::Error.WriteLine($_.Exception.Message); exit 1 }}");
    let encoded = base64::engine::general_purpose::STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    format!("powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand {encoded}")
}

fn remote_powershell_missing(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    (error.contains("powershell") && (error.contains("command not found") || error.contains("not found") || error.contains("not recognized") || error.contains("not windows")))
        || error.contains("sudo: command not found")
}

fn remote_signal_command(pid: u32, sig: &str, expected_start: Option<u64>) -> Result<String, String> {
    if !valid_process_signal(sig) {
        return Err("Unsupported process signal".to_string());
    }
    let expected = expected_start.ok_or("Process identity is unavailable; refresh the list")?;
    let script = r#"import os, signal, sys
pid, expected = map(int, sys.argv[1:3])
fd = os.pidfd_open(pid)
with open('/proc/%d/stat' % pid) as f:
    actual = int(f.read().rsplit(')', 1)[1].split()[19])
if actual != expected:
    sys.exit('Process changed or exited; refresh the list')
signal.pidfd_send_signal(fd, getattr(signal, 'SIG' + sys.argv[3]))
"#;
    Ok(format!("python3 -c {} {} {} {}", crate::remote::shell_quote(script), pid, expected, sig))
}

fn valid_process_signal(sig: &str) -> bool {
    matches!(sig, "STOP" | "CONT" | "TERM" | "KILL")
}

fn run_remote_process_command(host: &SshRemoteHost, command: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let protected = crate::ssh_credentials::protected_password(host).transpose()?;
    #[cfg(not(target_os = "linux"))]
    let protected: Option<zeroize::Zeroizing<String>> = None;
    let password = protected.as_ref().map_or_else(|| host.password.trim(), |secret| secret.trim());
    crate::remote::validate_password_line(password)?;
    let sudo = if password.is_empty() { "sudo -n" } else { "sudo -S -p ''" };
    let script = format!("({command}) 2>/dev/null || {sudo} {command}");
    let mut cmd = if password.is_empty() {
        build_ssh_command(host, &script)
    } else {
        crate::remote::build_ssh_pipe_command(host, &script)
    };
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|error| format!("SSH command failed: {error}"))?;
    let write_error = child.stdin.take().and_then(|mut stdin| {
        if password.is_empty() { None } else { writeln!(stdin, "{password}").err() }
    });
    let out = child.wait_with_output().map_err(|error| format!("SSH command failed: {error}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let error = String::from_utf8_lossy(&out.stderr);
        Err(if !error.trim().is_empty() { error.trim().to_string() } else if let Some(error) = write_error { format!("Could not send sudo password: {error}") } else { "Remote process command failed".to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn graceful_stop_rejects_a_changed_process_identity() {
        let pid = std::process::id();
        let marker = super::windows_process_start_marker(pid).unwrap();
        let error =
            super::graceful_stop_windows_process(pid, Some(marker.wrapping_add(1))).unwrap_err();
        assert!(error.contains("changed or exited"), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn force_stop_rejects_a_changed_process_identity() {
        let pid = std::process::id();
        let marker = super::windows_process_start_marker(pid).unwrap();
        let error =
            super::force_stop_windows_process(pid, Some(marker.wrapping_add(1))).unwrap_err();
        assert!(error.contains("changed or exited"), "{error}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn local_signal_rejects_a_changed_process_identity() {
        let pid = std::process::id();
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let marker = crate::sensors::parse_proc_start_marker(&stat).unwrap();
        let error = super::send_local_signal(pid, "TERM", Some(marker.wrapping_add(1))).unwrap_err();
        assert!(error.contains("changed or exited"), "{error}");
    }

    #[test]
    fn scheduling_commands_require_a_process_identity() {
        assert!(super::guarded_remote_process_command(42, None, "renice -n 0 -p 42").is_err());
        assert!(super::guarded_remote_process_command(42, Some(100), "renice -n 0 -p 42").unwrap().ends_with(" 42 100 renice -n 0 -p 42"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn scheduling_rejects_a_changed_process_identity() {
        let pid = std::process::id();
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let marker = crate::sensors::parse_proc_start_marker(&stat).unwrap();
        assert!(super::verify_local_process(pid, Some(marker)).is_ok());
        assert!(super::verify_local_process(pid, Some(marker.wrapping_add(1))).is_err());
    }

    #[test]
    fn remote_signal_requires_identity_and_valid_signal() {
        assert!(super::remote_signal_command(42, "TERM", None).is_err());
        assert!(super::remote_signal_command(42, "TERM; id", Some(100)).is_err());
        assert!(super::remote_signal_command(42, "TERM", Some(100)).unwrap().ends_with(" 42 100 TERM"));
    }

    #[test]
    fn process_signals_reject_shell_input() {
        assert!(valid_process_signal("TERM"));
        assert!(!valid_process_signal("TERM; id"));
        assert!(!valid_process_signal(""));
    }

    #[test]
    fn remote_windows_signal_is_encoded_and_checks_process_identity() {
        use base64::Engine;
        let command = super::remote_windows_signal_command(42, "KILL", 1337);
        let encoded = command.strip_prefix("powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand ").unwrap();
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
        let words = bytes.chunks_exact(2).map(|word| u16::from_le_bytes([word[0], word[1]])).collect::<Vec<_>>();
        let script = String::from_utf16(&words).unwrap();
        assert!(script.contains("ToFileTimeUtc() -ne [int64]1337"));
        assert!(script.contains("Stop-Process -Id 42 -Force"));
        assert!(super::remote_powershell_missing("powershell.exe: command not found"));
        assert!(!super::remote_powershell_missing("Process changed or exited; refresh the list"));
    }

    #[test]
    fn test_parse_memory_maps() {
        let maps = "00400000-00452000 r-xp 00000000 08:02 173521 /usr/bin/dbus-daemon\n7fff5be00000-7fff5be21000 rw-p 00000000 00:00 0 [stack]";
        let entries = parse_memory_maps(maps);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].address, "00400000-00452000");
        assert_eq!(entries[0].perms, "r-xp");
        assert_eq!(entries[0].pathname, "/usr/bin/dbus-daemon");
        assert_eq!(entries[1].pathname, "[stack]");
    }

    #[test]
    fn test_parse_open_files() {
        let raw = "lrwx------ 1 user user 64 Oct 12 10:00 0 -> /dev/pts/1\nlr-x------ 1 user user 64 Oct 12 10:00 3 -> /etc/hosts";
        let entries = parse_open_files(raw);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].fd, "0");
        assert_eq!(entries[0].path, "/dev/pts/1");
        assert_eq!(entries[1].fd, "3");
        assert_eq!(entries[1].path, "/etc/hosts");
    }

    #[test]
    fn test_parse_affinity_list() {
        assert_eq!(parse_affinity_list("pid 123's current affinity list: 0-3").unwrap(), vec![0, 1, 2, 3]);
        assert_eq!(parse_affinity_list("pid 123's current affinity list: 0,2,4").unwrap(), vec![0, 2, 4]);
    }
}
