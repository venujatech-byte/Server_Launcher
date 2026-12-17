use super::*;

impl Service {
    fn log_process_health(&mut self, pid: u32, alive: bool) {
        let now = std::time::Instant::now();
        if !alive || self.last_health_log.is_none_or(|last| now - last >= Duration::from_secs(5)) {
            self.last_health_log = Some(now);
            let state = if alive { "running" } else { "exited" };
            launcher_logs::record(
                if alive { Level::Debug } else { Level::Warn },
                Source::System,
                Some(&self.config.name),
                format!("Process health check {pid}: {state}"),
            );
        }
    }

    pub fn poll_status(&mut self, sys: &System) {
        // Fast path: if service is completely stopped and no restart scheduled, do nothing
        if self.state == ServiceState::Stopped && self.child_handle.is_none() && self.pid.is_none() && self.restart_at.is_none() {
            self.port_open = false;
            self.cpu_usage = 0.0;
            self.memory_mb = 0.0;
            return;
        }

        // Check pending auto-restart timer
        if let Some(restart_time) = self.restart_at {
            if std::time::Instant::now() >= restart_time {
                self.restart_at = None;
                self.append_log(
                    "[launcher] Auto-restarting crashed service now...".to_string(),
                    LogKind::Launcher,
                );
                self.start();
                return;
            } else {
                // Keep Errored state while waiting for restart delay
                return;
            }
        }

        if self.config.own_console {
            let pid_file = pid_file(&self.config).ok();
            // Unix terminal wrappers publish their shell PID after the terminal starts.
            if let Some(ProcessRecord::Legacy(pid)) = read_process_record(&self.config) {
                if pid > 0 {
                    if self.pid != Some(pid) {
                        if let Some(run) = &self.command_run {
                            run.started(pid);
                        }
                    }
                    self.pid = Some(pid);
                    self.save_process_identity(pid);
                }
            }

            if let Some(pid) = self.pid {
                {
                    let alive = refresh_process_alive(pid);
                    self.log_process_health(pid, alive);
                    if !alive {
                        self.state = ServiceState::Stopped;
                        self.pid = None;
                        let status = self.child_handle.take()
                            .and_then(|mut child| child.try_wait().ok().flatten());
                        if let Some(run) = self.command_run.take() {
                            run.finish(status, false);
                        }
                        self.started_at = None;
                        self.cpu_usage = 0.0;
                        self.memory_mb = 0.0;
                        self.port_open = false;
                        if let Some(path) = &pid_file { let _ = std::fs::remove_file(path); }

                        self.append_log(
                            "[launcher] Console process terminated.".to_string(),
                            LogKind::Launcher,
                        );

                        if self.config.auto_restart {
                            let now = std::time::Instant::now();
                            self.crash_timestamps.retain(|&t| now.duration_since(t) < Duration::from_secs(10));
                            self.crash_timestamps.push(now);

                            if self.crash_timestamps.len() > 5 {
                                self.append_log(
                                    "[launcher] Crash loop detected (>5 crashes in 10s). Auto-restart paused. Click 'Start' to retry.".to_string(),
                                    LogKind::Error,
                                );
                                self.restart_at = None;
                            } else {
                                self.state = ServiceState::Errored;
                                self.append_log(
                                    "[launcher] Auto-restart on crash enabled. Restarting in 2 seconds...".to_string(),
                                    LogKind::Warning,
                                );
                                self.restart_at = Some(now + Duration::from_millis(2000));
                            }
                        }
                        return;
                    } else {
                        self.state = ServiceState::Running;
                    }
                }
            }
        } else if let Some(child) = &mut self.child_handle {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if let Some(run) = self.command_run.take() {
                        run.finish(Some(status), false);
                    }
                    self.pid = None;
                    self.child_handle = None;
                    self.stdin_writer = None;
                    self.started_at = None;
                    self.cpu_usage = 0.0;
                    self.memory_mb = 0.0;
                    self.port_open = false;

                    let is_crash = !status.success();
                    if is_crash {
                        self.state = ServiceState::Errored;
                        self.append_log(
                            format!("[launcher] Process crashed with status: {}", status),
                            LogKind::Error,
                        );
                    } else {
                        self.state = ServiceState::Stopped;
                        self.append_log(
                            format!("[launcher] Process exited with status: {}", status),
                            LogKind::Launcher,
                        );
                    }

                    if self.config.auto_restart {
                        let now = std::time::Instant::now();
                        self.crash_timestamps.retain(|&t| now.duration_since(t) < Duration::from_secs(10));
                        self.crash_timestamps.push(now);

                        if self.crash_timestamps.len() > 5 {
                            self.append_log(
                                "[launcher] Crash loop detected (>5 crashes in 10s). Auto-restart paused. Click 'Start' to retry.".to_string(),
                                LogKind::Error,
                            );
                            self.restart_at = None;
                        } else {
                            self.state = ServiceState::Errored;
                            self.append_log(
                                "[launcher] Auto-restart on crash enabled. Restarting in 2 seconds...".to_string(),
                                LogKind::Warning,
                            );
                            self.restart_at = Some(now + Duration::from_millis(2000));
                        }
                    }
                    return;
                }
                Ok(None) => {
                    if let Some(pid) = self.pid {
                        self.log_process_health(pid, true);
                    }
                    self.state = ServiceState::Running;
                }
                Err(error) => {
                    launcher_logs::record(Level::Warn, Source::System, Some(&self.config.name), error.to_string());
                }
            }
        } else if let Some(pid) = self.pid {
            let alive = refresh_process_alive(pid);
            self.log_process_health(pid, alive);

            if !alive {
                self.state = ServiceState::Stopped;
                self.pid = None;
                self.child_handle = None;
                self.started_at = None;
                self.cpu_usage = 0.0;
                self.memory_mb = 0.0;
                self.port_open = false;
                if let Ok(path) = pid_file(&self.config) { let _ = std::fs::remove_file(path); }

                self.append_log(
                    "[launcher] Attached process terminated.".to_string(),
                    LogKind::Launcher,
                );

                if self.config.auto_restart {
                    let now = std::time::Instant::now();
                    self.crash_timestamps.retain(|&t| now.duration_since(t) < Duration::from_secs(10));
                    self.crash_timestamps.push(now);

                    if self.crash_timestamps.len() > 5 {
                        self.append_log(
                            "[launcher] Crash loop detected (>5 crashes in 10s). Auto-restart paused. Click 'Start' to retry.".to_string(),
                            LogKind::Error,
                        );
                        self.restart_at = None;
                    } else {
                        self.state = ServiceState::Errored;
                        self.append_log(
                            "[launcher] Auto-restart on crash enabled. Restarting in 2 seconds...".to_string(),
                            LogKind::Warning,
                        );
                        self.restart_at = Some(now + Duration::from_millis(2000));
                    }
                }
                return;
            } else {
                self.state = ServiceState::Running;
            }
        }

        // Poll stats across main pid and child processes (ONLY when active)
        if let Some(pid) = self.pid {
            let pids = process_tree_pids(Pid::from_u32(pid), sys.processes().iter()
                .filter(|(_, process)| process.thread_kind().is_none())
                .map(|(&pid, process)| (pid, process.parent())));
            self.cpu_usage = pids.iter().filter_map(|pid| sys.process(*pid)).map(|process| process.cpu_usage()).sum();
            #[cfg(target_os = "linux")]
            {
                let total_rss_kb: u64 = pids.iter().map(|pid| get_proc_rss_kb_linux(pid.as_u32())).sum();
                self.memory_mb = (total_rss_kb as f32) / 1024.0;
            }
            #[cfg(not(target_os = "linux"))]
            {
                let total_mem_bytes: u64 = pids.iter().filter_map(|pid| sys.process(*pid)).map(|process| process.memory()).sum();
                self.memory_mb = (total_mem_bytes as f32) / (1024.0 * 1024.0);
            }

            // Poll port if configured — rate-limited to every 5s to avoid I/O overhead
            if self.config.port > 0 {
                if self.last_port_check.elapsed() >= Duration::from_secs(5) {
                    let addr = SocketAddr::from(([127, 0, 0, 1], self.config.port));
                    self.port_open = TcpStream::connect_timeout(&addr, Duration::from_millis(20)).is_ok();
                    self.last_port_check = std::time::Instant::now();
                    launcher_logs::record(
                        Level::Debug,
                        Source::System,
                        Some(&self.config.name),
                        format!("TCP port check {}: {}", self.config.port, if self.port_open { "open" } else { "closed" }),
                    );
                }
            }
        } else {
            self.port_open = false;
        }
    }
}

#[cfg(target_os = "linux")]
pub fn get_proc_rss_kb_linux(pid: u32) -> u64 {
    // Check if this PID is a thread group leader (process) or internal thread
    if let Ok(status) = std::fs::read_to_string(format!("/proc/{}/status", pid)) {
        let mut tgid = pid;
        for line in status.lines() {
            if line.starts_with("Tgid:") {
                if let Some(num) = line.split_whitespace().nth(1) {
                    if let Ok(t) = num.parse::<u32>() {
                        tgid = t;
                    }
                }
            }
        }
        if tgid != pid {
            return 0; // Skip thread; its memory is already accounted for by the leader
        }
    }

    // Try smaps_rollup for Rss
    if let Ok(content) = std::fs::read_to_string(format!("/proc/{}/smaps_rollup", pid)) {
        for line in content.lines() {
            if line.starts_with("Rss:") {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 2 {
                    if let Ok(kb) = parts[1].parse::<u64>() {
                        return kb;
                    }
                }
            }
        }
    }

    // Fallback to /proc/{pid}/status VmRSS
    if let Ok(content) = std::fs::read_to_string(format!("/proc/{}/status", pid)) {
        for line in content.lines() {
            if line.starts_with("VmRSS:") {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 2 {
                    if let Ok(kb) = parts[1].parse::<u64>() {
                        return kb;
                    }
                }
            }
        }
    }
    0
}
