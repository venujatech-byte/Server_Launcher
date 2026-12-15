impl LauncherApp {
    fn ensure_inline_session(
        &mut self,
        port: u16,
        name: &str,
        pid: Option<u32>,
        cmd_str: &str,
        cwd_str: &str,
    ) {
        if !self.inline_terminal_sessions.contains_key(&port) {
            let logs = Arc::new(Mutex::new(VecDeque::with_capacity(1000)));
            let pid_str = pid.map(|p| p.to_string()).unwrap_or_else(|| "unavailable".to_string());
            let entry_welcome = crate::service::LogEntry::new(
                format!("[console] Opened for {} (Port :{}, PID {})", name, port, pid_str),
                crate::service::LogKind::Launcher,
            );
            if let Ok(mut l) = logs.lock() {
                l.push_back(entry_welcome);
                if !cwd_str.is_empty() {
                    l.push_back(crate::service::LogEntry::new(
                        format!("[console] Command directory: {}", cwd_str),
                        crate::service::LogKind::Launcher,
                    ));
                }
                if !cmd_str.is_empty() {
                    l.push_back(crate::service::LogEntry::new(
                        format!("[console] Process command: {}", cmd_str),
                        crate::service::LogKind::Launcher,
                    ));
                }
            }

            self.inline_terminal_sessions.insert(
                port,
                ExternalTerminalSession {
                    logs,
                },
            );

            // Fetch initial journald or process output in background thread
            self.refresh_inline_logs(port, pid, cwd_str);
        }
    }

    fn refresh_inline_logs(&self, port: u16, pid: Option<u32>, cwd: &str) {
        if let Some(session) = self.inline_terminal_sessions.get(&port) {
            let logs_clone = session.logs.clone();
            let _ = cwd;
            launcher_core::runtime_work::spawn(move || {
                if let Some(pid_val) = pid {
                    // 1. Try reading journalctl logs for this PID
                    let output = std::process::Command::new("journalctl")
                        .args(&["--no-pager", "-n", "35", &format!("_PID={}", pid_val)])
                        .output();

                    if let Ok(out) = output {
                        let text = String::from_utf8_lossy(&out.stdout);
                        let mut has_lines = false;
                        for line in text.lines() {
                            if !line.trim().is_empty() && !line.starts_with("-- No entries --") {
                                has_lines = true;
                                crate::service::push_log_line(line, &logs_clone, 1000, crate::service::LogKind::Stdout);
                            }
                        }
                        if has_lines {
                            return;
                        }
                    }

                    // 2. Check if /proc/<pid>/fd/1 is a log file
                    #[cfg(target_os = "linux")]
                    {
                        let fd1_path = format!("/proc/{}/fd/1", pid_val);
                        if let Ok(target) = std::fs::read_link(&fd1_path) {
                            if target.is_file() {
                                let output = std::process::Command::new("tail")
                                    .args(&["-n", "30", &target.to_string_lossy()])
                                    .output();
                                if let Ok(out) = output {
                                    let text = String::from_utf8_lossy(&out.stdout);
                                    for line in text.lines() {
                                        crate::service::push_log_line(line, &logs_clone, 1000, crate::service::LogKind::Stdout);
                                    }
                                }
                            }
                        }
                    }
                }
            });
        }
    }

    fn run_inline_command(&self, port: u16, cmd: &str, cwd: &str) {
        if let Some(session) = self.inline_terminal_sessions.get(&port) {
            let logs_clone = session.logs.clone();
            let cmd_str = cmd.to_string();
            let cwd_owned = if cwd.is_empty() { ".".to_string() } else { cwd.to_string() };

            crate::service::push_log_line(&format!("> {}", cmd), &logs_clone, 1000, crate::service::LogKind::Stdin);

            launcher_core::runtime_work::spawn(move || {
                #[cfg(target_os = "windows")]
                let mut c = std::process::Command::new("cmd.exe");
                #[cfg(target_os = "windows")]
                c.args(&["/C", &cmd_str]);

                #[cfg(not(target_os = "windows"))]
                let mut c = std::process::Command::new("sh");
                #[cfg(not(target_os = "windows"))]
                c.args(&["-c", &cmd_str]);

                c.current_dir(&cwd_owned);
                let empty_env = std::collections::HashMap::new();
                crate::service::prepare_environment(&mut c, &cwd_owned, &empty_env);

                if let Err(error) = crate::service::execute_logged_action(&mut c, logs_clone.clone(), 1000, None) {
                    crate::service::push_log_line(
                        &format!("[error] Failed to execute: {error}"),
                        &logs_clone,
                        1000,
                        crate::service::LogKind::Error,
                    );
                }
            });
        }
    }

    fn clear_inline_logs(&self, port: u16) {
        if let Some(session) = self.inline_terminal_sessions.get(&port) {
            if let Ok(mut l) = session.logs.lock() {
                l.clear();
            }
        }
    }
}
