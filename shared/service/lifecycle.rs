use super::*;

impl Service {
    pub fn start(&mut self) {
        self.restart_at = None;
        if self.state == ServiceState::Running || self.state == ServiceState::Starting {
            return;
        }

        self.append_log(
            format!("[launcher] Starting service: {} ...", self.config.name),
            LogKind::Launcher,
        );
        self.state = ServiceState::Starting;
        self.last_health_log = None;
        if let Ok(path) = pid_file(&self.config) { let _ = std::fs::remove_file(path); }

        let cmd_str = self.config.command.clone();
        let cwd_str = self.config.cwd.clone();
        let env_vars = self.config.env.clone();

        // 1. If own_console is enabled, launch in terminal window
        if self.config.own_console {
            self.append_log(
                "[launcher] Launching in external console window...".to_string(),
                LogKind::Launcher,
            );
            match terminal::spawn_own_console(
                &self.config.key,
                &self.config.name,
                &cmd_str,
                &cwd_str,
                &env_vars,
            ) {
                Ok((child, run)) => {
                    let pid = child.id();
                    self.command_run = Some(run);
                    self.pid = Some(pid);
                    self.started_at = Some(std::time::Instant::now());
                    self.state = ServiceState::Running;
                    self.append_log(
                        format!("[launcher] Running in console window (PID: {})", pid),
                        LogKind::Launcher,
                    );
                    #[cfg(target_os = "windows")]
                    self.save_process_identity(pid);
                    self.child_handle = Some(child);
                    return;
                }
                Err(err) => {
                    self.append_log(
                        format!(
                            "[launcher] Failed to open external console ({}), falling back to embedded mode",
                            err
                        ),
                        LogKind::Warning,
                    );
                }
            }
        }

        let mut cmd;
        #[cfg(target_os = "windows")]
        {
            cmd = Command::new("cmd.exe");
            cmd.args(&["/C", &cmd_str]);
        }

        #[cfg(not(target_os = "windows"))]
        {
            cmd = Command::new("sh");
            cmd.args(&["-c", &cmd_str]);
            // On Unix systems, set process group to easily terminate all child processes
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
        }

        if !cwd_str.is_empty() && cwd_str != "." {
            cmd.current_dir(&cwd_str);
        }

        prepare_environment(&mut cmd, &cwd_str, &env_vars);

        let run = Run::new(&cmd, Source::ServerProcess, Some(&self.config.name));
        match spawn_child(cmd) {
            Ok((child, io)) => {
                let pid = child.id();
                run.started(pid);
                self.pid = Some(pid);
                self.started_at = Some(std::time::Instant::now());
                self.state = ServiceState::Running;

                self.save_process_identity(pid);

                self.append_log(
                    format!("[launcher] Process spawned (PID: {})", pid),
                    LogKind::Launcher,
                );

                match io {
                    #[cfg(unix)]
                    SpawnedIo::Pty { reader, writer } => {
                        #[cfg(target_os = "linux")]
                        let reader = pty_master::Master(reader);
                        self.stdin_writer = Some(Arc::new(Mutex::new(Box::new(writer))));
                        spawn_logged_stream_reader(
                            reader,
                            Arc::clone(&self.logs),
                            self.max_logs,
                            LogKind::Stdout,
                            None,
                            run.clone(),
                        );
                    }
                    SpawnedIo::Piped { stdin, stdout, stderr } => {
                        if let Some(sin) = stdin {
                            self.stdin_writer = Some(Arc::new(Mutex::new(Box::new(sin))));
                        }
                        if let Some(sout) = stdout {
                            spawn_logged_stream_reader(
                                sout,
                                Arc::clone(&self.logs),
                                self.max_logs,
                                LogKind::Stdout,
                                None,
                                run.clone(),
                            );
                        }
                        if let Some(serr) = stderr {
                            spawn_logged_stream_reader(
                                serr,
                                Arc::clone(&self.logs),
                                self.max_logs,
                                LogKind::Stderr,
                                None,
                                run.clone(),
                            );
                        }
                    }
                }

                self.command_run = Some(run);
                self.child_handle = Some(child);
            }
            Err(err) => {
                run.finish(None, false);
                self.state = ServiceState::Errored;
                self.append_log(
                    format!("[launcher] Failed to start service: {}", err),
                    LogKind::Error,
                );
            }
        }
    }

    pub fn stop(&mut self) {
        self.restart_at = None;
        if self.state == ServiceState::Stopped {
            return;
        }

        self.state = ServiceState::Stopping;
        self.append_log(
            format!("[launcher] Stopping service: {} ...", self.config.name),
            LogKind::Launcher,
        );

        if !self.config.stop_command.trim().is_empty() {
            let stop_cmd = self.config.stop_command.clone();
            let cwd = self.config.cwd.clone();
            let server = self.config.name.clone();
            launcher_core::runtime_work::spawn(move || {
                #[cfg(target_os = "windows")]
                let (shell, flag) = ("cmd.exe", "/C");
                #[cfg(not(target_os = "windows"))]
                let (shell, flag) = ("sh", "-c");
                let mut cmd = Command::new(shell);
                cmd.args([flag, &stop_cmd]).current_dir(cwd).stdin(Stdio::null());
                let logs = Arc::new(Mutex::new(VecDeque::new()));
                let _ = execute_logged_action(&mut cmd, logs, 0, Some(&server));
            });
        }

        if let Ok(path) = pid_file(&self.config) { let _ = std::fs::remove_file(path); }

        if let Some(pid) = self.pid {
            #[cfg(target_os = "windows")]
            crate::service_platform::stop_process_tree(pid);

            #[cfg(not(target_os = "windows"))]
            {
                #[cfg(unix)]
                unsafe {
                    // Try graceful SIGTERM to process group, then direct process
                    libc::kill(-(pid as i32), libc::SIGTERM);
                    libc::kill(pid as i32, libc::SIGTERM);
                }
            }
        }

        if let Some(mut child) = self.child_handle.take() {
            let _ = child.kill();
            let status = child.wait().ok();
            if let Some(run) = self.command_run.take() {
                run.finish(status, true);
            }
        }

        self.pid = None;
        self.stdin_writer = None;
        self.started_at = None;
        self.state = ServiceState::Stopped;
        self.cpu_usage = 0.0;
        self.memory_mb = 0.0;
        self.append_log("[launcher] Service stopped.".to_string(), LogKind::Launcher);
    }

    pub fn restart(&mut self) {
        self.append_log(format!("[launcher] Restarting service: {}", self.config.name), LogKind::Launcher);
        self.stop();
        self.start();
    }

    pub fn uptime_formatted(&self) -> String {
        if let Some(start) = self.started_at {
            let secs = start.elapsed().as_secs();
            let h = secs / 3600;
            let m = (secs % 3600) / 60;
            let s = secs % 60;
            if h > 0 {
                format!("{}h {:02}m", h, m)
            } else if m > 0 {
                format!("{}m {:02}s", m, s)
            } else {
                format!("{}s", s)
            }
        } else {
            String::new()
        }
    }

    pub fn is_active(&self) -> bool {
        self.state == ServiceState::Running
            || self.state == ServiceState::Starting
            || self.stdin_writer.is_some()
            || self.child_handle.is_some()
            || self.pid.is_some()
    }

    pub fn send_input(&self, input_text: &str) {
        if let Some(stdin_mutex) = &self.stdin_writer {
            if let Ok(mut writer) = stdin_mutex.lock() {
                let _ = writeln!(writer, "{}", input_text);
                let _ = writer.flush();
                self.append_log(format!("> {}", input_text), LogKind::Stdin);
                return;
            }
        }

        #[cfg(target_os = "linux")]
        if let Some(pid) = self.pid {
            let stdin_path = format!("/proc/{}/fd/0", pid);
            if let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(&stdin_path) {
                let _ = writeln!(file, "{}", input_text);
                let _ = file.flush();
                self.append_log(format!("> {}", input_text), LogKind::Stdin);
                return;
            }
        }

        self.append_log(
            format!("[warning] Cannot send '{}': server is not running or stdin is closed.", input_text),
            LogKind::Warning,
        );
    }

    pub fn send_interrupt(&self) {
        if let Some(pid) = self.pid {
            #[cfg(unix)]
            unsafe {
                libc::kill(-(pid as i32), libc::SIGINT);
            }
            #[cfg(target_os = "windows")]
            let message = crate::service_platform::interrupt(self, pid);
            #[cfg(not(target_os = "windows"))]
            let message = "[launcher] Sent interrupt (SIGINT)";
            self.append_log(message.to_string(), LogKind::Launcher);
        }
    }

    pub fn open_console(&self) {
        let name = self.config.name.clone();
        let pid = self.pid;
        let port = self.config.port;
        let cwd = self.config.cwd.clone();
        let cmd = self.config.command.clone();
        launcher_core::runtime_work::spawn(move || {
            let _ = launch_external_terminal(&name, pid, port, &cwd, &cmd);
        });
    }
}
