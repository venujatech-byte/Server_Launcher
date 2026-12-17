use crate::launcher_logs::{Level, Run, Source, Stream};
use crate::config::{CustomScript, SshRemoteHost};
use crate::remote::build_ssh_command;
use crate::service::{LogEntry, LogKind};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

#[path = "../../shared/script_askpass.rs"]
mod askpass;
pub use askpass::{check_local_sudo_needs_password, script_requires_sudo, validate_local_sudo_password, which_sudo};

#[path = "../../shared/script_remote_auth.rs"]
mod remote_auth;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptRunStatus {
    Idle,
    Running,
    Success(i32),
    Failed(String),
}

pub struct ScriptExecution {
    pub script_id: String,
    pub status: Arc<Mutex<ScriptRunStatus>>,
    pub logs: Arc<Mutex<VecDeque<LogEntry>>>,
    pub pid: Option<u32>,
    pub started_at: Option<Instant>,
    pub cancel_flag: Arc<AtomicBool>,
    pub local_child: Option<Arc<Mutex<Option<Child>>>>,
    pub askpass_dir: Option<std::path::PathBuf>,
}

#[path = "../../shared/script_drain.rs"]
mod script_drain;

include!("../../shared/script_run_state.rs");

#[allow(dead_code)]
pub(crate) fn fence_local_script_shells() -> bool {
    LOCAL_SCRIPTS.fence()
}


impl ScriptExecution {
    pub fn new(script_id: String) -> Self {
        Self {
            script_id,
            status: Arc::new(Mutex::new(ScriptRunStatus::Idle)),
            logs: Arc::new(Mutex::new(VecDeque::new())),
            pid: None,
            started_at: None,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            local_child: None,
            askpass_dir: None,
        }
    }

    pub fn stop(&mut self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        if let Some(pid) = self.pid {
            #[cfg(windows)]
            if self
                .status
                .lock()
                .map(|status| *status == ScriptRunStatus::Running)
                .unwrap_or(false)
            {
                crate::commands::stop_process_tree(pid);
            }
            #[cfg(unix)]
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
                libc::kill(pid as i32, libc::SIGKILL);
            }
        }
        if let Some(child_arc) = &self.local_child {
            if let Ok(mut lock) = child_arc.lock() {
                if let Some(child) = lock.as_mut() {
                    let _ = child.kill();
                }
            }
        }
        if let Some(dir) = self.askpass_dir.take() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        if let Ok(mut st) = self.status.lock() {
            if *st == ScriptRunStatus::Running {
                *st = ScriptRunStatus::Failed("Stopped by user".to_string());
            }
        }
    }
}

pub fn execute_local_script(
    script: &CustomScript,
    execution: &mut ScriptExecution,
    sudo_password: Option<&str>,
) {
    execute_local_script_on(script, execution, sudo_password, &LOCAL_SCRIPTS);
}

fn execute_local_script_on(
    script: &CustomScript,
    execution: &mut ScriptExecution,
    sudo_password: Option<&str>,
    drain: &script_drain::ScriptDrain,
) {
    let Some(completion) = drain.reserve() else {
        return;
    };
    execution.begin_run();
    let status_arc = Arc::clone(&execution.status);
    let logs_arc = Arc::clone(&execution.logs);

    let shell = if script.shell.trim().is_empty() {
        if cfg!(windows) {
            "powershell.exe"
        } else {
            "bash"
        }
    } else {
        script.shell.trim()
    };

    let askpass_setup = askpass::setup(sudo_password);

    let mut cmd = Command::new(shell);
    let script_cmd =
        if askpass_setup.is_some() && (shell == "bash" || shell == "sh" || shell == "zsh") {
            format!(
                "shopt -s expand_aliases 2>/dev/null; alias sudo='sudo -A'; {}",
                script.script
            )
        } else {
            script.script.clone()
        };

    if shell.eq_ignore_ascii_case("cmd") || shell.eq_ignore_ascii_case("cmd.exe") {
        cmd.args(["/D", "/S", "/C"]).arg(&script_cmd);
    } else if ["powershell", "powershell.exe", "pwsh", "pwsh.exe"]
        .iter()
        .any(|name| shell.eq_ignore_ascii_case(name))
    {
        cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); & {{ {} }}; if (-not $?) {{ exit 1 }}; if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }}", script_cmd));
    } else {
        cmd.arg("-c").arg(&script_cmd);
    }
    crate::commands::hide_console(&mut cmd);

    let cwd = script.cwd.trim();
    if !cwd.is_empty() {
        cmd.current_dir(cwd);
    }

    if let Some((ref dir, ref askpass)) = askpass_setup {
        execution.askpass_dir = Some(dir.clone());
        cmd.env("SUDO_ASKPASS", askpass.to_string_lossy().as_ref());
        let current_path = std::env::var("PATH").unwrap_or_default();
        cmd.env("PATH", format!("{}:{}", dir.display(), current_path));
        if std::env::var("DISPLAY").is_err() {
            cmd.env("DISPLAY", ":0");
        }
    }

    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let run = Run::new(&cmd, Source::Launcher, None);
    if let Some(password) = sudo_password {
        run.redact_secret(password);
    }
    let cancelled = execution.cancel_flag.clone();
    match crate::service::spawn_logged(&mut cmd, &run) {
        Ok(mut child) => {
            let pid = child.id();
            execution.pid = Some(pid);
            let child_arc = Arc::new(Mutex::new(None));
            execution.local_child = Some(Arc::clone(&child_arc));

            let stdout = child.stdout.take();
            let stderr = child.stderr.take();

            {
                let mut l = logs_arc.lock().unwrap();
                l.push_back(LogEntry::new(
                    format!(
                        "▶ Starting script '{}' (PID: {}, shell: {})...",
                        script.name, pid, shell
                    ),
                    LogKind::Launcher,
                ));
            }

            // Spawn thread to read stdout
            let logs_out = Arc::clone(&logs_arc);
            let stdout = stdout.map(|out| {
                let output_run = run.clone();
                thread::spawn(move || {
                    let reader = BufReader::new(crate::service::LoggedReader::new(out, output_run, Stream::Stdout));
                    for line in reader.lines() {
                        if let Ok(l) = line {
                            let mut queue = logs_out.lock().unwrap();
                            queue.push_back(LogEntry::new(l, LogKind::Stdout));
                            if queue.len() > 10000 {
                                queue.pop_front();
                            }
                        }
                    }
                })
            });

            // Spawn thread to read stderr
            let logs_err = Arc::clone(&logs_arc);
            let stderr = stderr.map(|err| {
                let output_run = run.clone();
                thread::spawn(move || {
                    let reader = BufReader::new(crate::service::LoggedReader::new(err, output_run, Stream::Stderr));
                    for line in reader.lines() {
                        if let Ok(l) = line {
                            let mut queue = logs_err.lock().unwrap();
                            queue.push_back(LogEntry::new(l, LogKind::Stderr));
                            if queue.len() > 10000 {
                                queue.pop_front();
                            }
                        }
                    }
                })
            });

            // Spawn watcher thread for process exit
            let status_clone = Arc::clone(&status_arc);
            let logs_exit = Arc::clone(&logs_arc);
            let script_name = script.name.clone();
            let cleanup_dir = askpass_setup.as_ref().map(|(d, _)| d.clone());
            thread::spawn(move || {
                let result = child.wait();
                let exit = result.as_ref().ok().copied();
                run.finish(exit, cancelled.load(Ordering::Acquire));
                match result {
                    Ok(exit) => {
                        let code = exit.code().unwrap_or(if exit.success() { 0 } else { 1 });
                        let mut l = logs_exit.lock().unwrap();
                        if exit.success() {
                            l.push_back(LogEntry::new(
                                format!(
                                    "{} Script '{}' completed successfully (exit code: {}).",
                                    crate::lucide::CHECK,
                                    script_name,
                                    code
                                ),
                                LogKind::Launcher,
                            ));
                            if let Ok(mut st) = status_clone.lock() {
                                *st = ScriptRunStatus::Success(code);
                            }
                        } else {
                            l.push_back(LogEntry::new(
                                format!(
                                    "{} Script '{}' exited with status {}.",
                                    crate::lucide::X,
                                    script_name,
                                    code
                                ),
                                LogKind::Error,
                            ));
                            if let Ok(mut st) = status_clone.lock() {
                                *st = ScriptRunStatus::Failed(format!("Exited with code {}", code));
                            }
                        }
                    }
                    Err(e) => {
                        run.event(Level::Error, e.to_string());
                        let mut l = logs_exit.lock().unwrap();
                        l.push_back(LogEntry::new(
                            format!("{} Script wait error: {}", crate::lucide::X, e),
                            LogKind::Error,
                        ));
                        if let Ok(mut st) = status_clone.lock() {
                            *st = ScriptRunStatus::Failed(format!("Wait error: {}", e));
                        }
                    }
                }
                let cleaned = cleanup_dir.is_none_or(remove_local_askpass);
                // UI status still reflects shell exit, not eventual reader retirement.
                drop(run);
                completion.finish(exit, [stdout, stderr], cleaned);
            });
        }
        Err(e) => {
            let cleaned = askpass_setup.is_none_or(|(dir, _)| remove_local_askpass(dir));
            let mut l = logs_arc.lock().unwrap();
            l.push_back(LogEntry::new(
                format!(
                    "{} Failed to spawn script '{}': {}",
                    crate::lucide::X,
                    script.name,
                    e
                ),
                LogKind::Error,
            ));
            if let Ok(mut st) = status_arc.lock() {
                *st = ScriptRunStatus::Failed(format!("Spawn error: {}", e));
            }
            drop(l);
            drop(run);
            if cleaned {
                completion.spawn_failed();
            }
        }
    }
}

pub fn execute_remote_script(
    host: &SshRemoteHost,
    script: &CustomScript,
    execution: &mut ScriptExecution,
    sudo_password: Option<&str>,
) {
    execution.begin_run();
    let status_arc = Arc::clone(&execution.status);
    let logs_arc = Arc::clone(&execution.logs);

    let shell = if script.shell.trim().is_empty() {
        "bash"
    } else {
        script.shell.trim()
    };

    let sudo = match remote_auth::RemoteSudo::for_script(host, sudo_password, &script.script) {
        Ok(value) => value,
        Err(message) => {
            if let Ok(mut status) = status_arc.lock() {
                *status = ScriptRunStatus::Failed(message.into());
            }
            return;
        }
    };
    let plain_command = format!("{} -c {}", shell, shlex_quote(&script.script));
    let mut cmd = if let Some(sudo) = &sudo {
        let mut command =
            crate::remote::build_ssh_pipe_command(host, &sudo.command(shell, &script.script));
        command.stdin(Stdio::piped());
        command
    } else {
        build_ssh_command(host, &plain_command)
    };
    crate::commands::hide_console(&mut cmd);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let logged_command = build_ssh_command(host, &plain_command);
    let run = Run::remote(&logged_command, Source::Launcher, &host.id, Some(&host.name));
    run.redact_secret(&host.password);
    if let Some(sudo) = &sudo {
        sudo.redact(&run);
    }
    let cancelled = execution.cancel_flag.clone();
    match crate::service::spawn_logged(&mut cmd, &run) {
        Ok(mut child) => {
            if let Some(sudo) = &sudo {
                if sudo.send(&mut child).is_err() {
                    let _ = child.kill();
                    let result = child.wait();
                    run.finish(result.ok(), false);
                    let message = "Could not send the sudo credential to the verified SSH host.";
                    run.event(Level::Error, message);
                    if let Ok(mut status) = status_arc.lock() {
                        *status = ScriptRunStatus::Failed(message.into());
                    }
                    return;
                }
            }
            let pid = child.id();
            execution.pid = Some(pid);
            let child_arc = Arc::new(Mutex::new(Some(child)));
            execution.local_child = Some(Arc::clone(&child_arc));

            let stdout = {
                let mut lock = child_arc.lock().unwrap();
                lock.as_mut().and_then(|c| c.stdout.take())
            };
            let stderr = {
                let mut lock = child_arc.lock().unwrap();
                lock.as_mut().and_then(|c| c.stderr.take())
            };

            {
                let mut l = logs_arc.lock().unwrap();
                l.push_back(LogEntry::new(
                    format!(
                        "▶ Running remote script '{}' on {}@{}:{}...",
                        script.name, host.user, host.host, host.port
                    ),
                    LogKind::Launcher,
                ));
            }

            let logs_out = Arc::clone(&logs_arc);
            if let Some(out) = stdout {
                let output_run = run.clone();
                thread::spawn(move || {
                    let reader = BufReader::new(crate::service::LoggedReader::new(out, output_run.clone(), Stream::Stdout));
                    for line in reader.lines() {
                        if let Ok(l) = line {
                            let mut queue = logs_out.lock().unwrap();
                            queue.push_back(LogEntry::new(output_run.redact_output_for_display(&l), LogKind::Stdout));
                            if queue.len() > 10000 {
                                queue.pop_front();
                            }
                        }
                    }
                });
            }

            let logs_err = Arc::clone(&logs_arc);
            if let Some(err) = stderr {
                let output_run = run.clone();
                thread::spawn(move || {
                    let reader = BufReader::new(crate::service::LoggedReader::new(err, output_run.clone(), Stream::Stderr));
                    for line in reader.lines() {
                        if let Ok(l) = line {
                            let mut queue = logs_err.lock().unwrap();
                            queue.push_back(LogEntry::new(output_run.redact_output_for_display(&l), LogKind::Stderr));
                            if queue.len() > 10000 {
                                queue.pop_front();
                            }
                        }
                    }
                });
            }

            let status_clone = Arc::clone(&status_arc);
            let logs_exit = Arc::clone(&logs_arc);
            let script_name = script.name.clone();
            let child_arc_wait = Arc::clone(&child_arc);
            thread::spawn(move || {
                let res = {
                    let mut lock = child_arc_wait.lock().unwrap();
                    if let Some(child) = lock.as_mut() {
                        child.wait()
                    } else {
                        return;
                    }
                };

                run.finish(res.as_ref().ok().copied(), cancelled.load(Ordering::Acquire));
                match res {
                    Ok(exit) => {
                        let code = exit.code().unwrap_or(if exit.success() { 0 } else { 1 });
                        let mut l = logs_exit.lock().unwrap();
                        if exit.success() {
                            l.push_back(LogEntry::new(
                                format!(
                                    "{} Remote script '{}' completed successfully (exit code: {}).",
                                    crate::lucide::CHECK,
                                    script_name,
                                    code
                                ),
                                LogKind::Launcher,
                            ));
                            if let Ok(mut st) = status_clone.lock() {
                                *st = ScriptRunStatus::Success(code);
                            }
                        } else {
                            l.push_back(LogEntry::new(
                                format!(
                                    "{} Remote script '{}' finished with code {}.",
                                    crate::lucide::X,
                                    script_name,
                                    code
                                ),
                                LogKind::Error,
                            ));
                            if let Ok(mut st) = status_clone.lock() {
                                *st = ScriptRunStatus::Failed(format!("Exited with code {}", code));
                            }
                        }
                    }
                    Err(e) => {
                        run.event(Level::Error, e.to_string());
                        let mut l = logs_exit.lock().unwrap();
                        l.push_back(LogEntry::new(
                            format!("{} Remote script wait error: {}", crate::lucide::X, e),
                            LogKind::Error,
                        ));
                        if let Ok(mut st) = status_clone.lock() {
                            *st = ScriptRunStatus::Failed(format!("Wait error: {}", e));
                        }
                    }
                }
            });
        }
        Err(e) => {
            let mut l = logs_arc.lock().unwrap();
            l.push_back(LogEntry::new(
                format!(
                    "{} Failed to initiate remote script '{}': {}",
                    crate::lucide::X,
                    script.name,
                    e
                ),
                LogKind::Error,
            ));
            if let Ok(mut st) = status_arc.lock() {
                *st = ScriptRunStatus::Failed(format!("SSH spawn error: {}", e));
            }
        }
    }
}

pub fn shlex_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

#[derive(Debug, Clone, Default)]
pub struct ScriptModalState {
    pub open: bool,
    pub is_edit: bool,
    pub id: String,
    pub name: String,
    pub shell: String,
    pub cwd: String,
    pub script_body: String,
    pub autostart: bool,
    pub host_id: Option<String>,
    pub error: Option<String>,
}

impl ScriptModalState {
    pub fn open_create(&mut self, current_host: Option<String>) {
        self.open = true;
        self.is_edit = false;
        self.id = format!("script_{}", chrono::Utc::now().timestamp_millis());
        self.name = String::new();
        self.shell = if cfg!(windows) && current_host.is_none() {
            "powershell.exe"
        } else {
            "bash"
        }
        .to_string();
        self.cwd = String::new();
        self.script_body = "#!/bin/bash\necho \"Running custom script...\"\n".to_string();
        if cfg!(windows) && current_host.is_none() {
            self.script_body = "Write-Output 'Running custom script...'\n".to_string();
        }
        self.autostart = false;
        self.host_id = current_host;
        self.error = None;
    }

    pub fn open_edit(&mut self, script: &CustomScript) {
        self.open = true;
        self.is_edit = true;
        self.id = script.id.clone();
        self.name = script.name.clone();
        self.shell = script.shell.clone();
        self.cwd = script.cwd.clone();
        self.script_body = script.script.clone();
        self.autostart = script.autostart;
        self.host_id = script.host_id.clone();
        self.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_script_default_matches_platform_and_remote_stays_bash() {
        let mut state = ScriptModalState::default();
        state.open_create(None);
        assert_eq!(
            state.shell,
            if cfg!(windows) {
                "powershell.exe"
            } else {
                "bash"
            }
        );
        if cfg!(windows) {
            assert!(state.script_body.starts_with("Write-Output"));
        }
        state.open_create(Some("linux-host".into()));
        assert_eq!(state.shell, "bash");
        assert!(state.script_body.starts_with("#!/bin/bash"));
    }

    #[test]
    fn test_shlex_quote() {
        assert_eq!(shlex_quote("hello"), "'hello'");
        assert_eq!(shlex_quote("don't fail"), "'don'\"'\"'t fail'");
    }

    #[test]
    fn test_script_modal_state_create_and_edit() {
        let mut state = ScriptModalState::default();
        state.open_create(Some("remote_1".to_string()));
        assert!(state.open);
        assert!(!state.is_edit);
        assert_eq!(state.host_id, Some("remote_1".to_string()));
        assert_eq!(state.shell, "bash");

        let script = CustomScript {
            id: "s1".to_string(),
            name: "Test Script".to_string(),
            script: "echo 123".to_string(),
            shell: "python3".to_string(),
            cwd: "/tmp".to_string(),
            autostart: true,
            host_id: None,
        };

        state.open_edit(&script);
        assert!(state.is_edit);
        assert_eq!(state.name, "Test Script");
        assert_eq!(state.shell, "python3");
        assert_eq!(state.cwd, "/tmp");
        assert!(state.autostart);
    }

    #[test]
    fn test_script_requires_sudo() {
        assert!(script_requires_sudo("sudo apt update"));
        assert!(script_requires_sudo("sudo -E systemctl restart nginx"));
        assert!(script_requires_sudo("echo 'hello' | sudo tee /etc/issue"));
        assert!(script_requires_sudo(
            "cd /var/www && sudo chown -R www-data:www-data ."
        ));
        assert!(script_requires_sudo("/usr/bin/sudo ls"));
        assert!(script_requires_sudo("pkexec gparted"));
        assert!(script_requires_sudo("doas reboot"));

        // Negative cases
        assert!(!script_requires_sudo("ls -la"));
        assert!(!script_requires_sudo("echo 'sudo is not executed here'"));
        assert!(!script_requires_sudo("# sudo apt update"));
        assert!(!script_requires_sudo("echo \"don't run sudo\""));
    }
}
