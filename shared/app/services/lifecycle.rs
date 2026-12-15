impl LauncherApp {
    fn start_all(&mut self) {
        for s in &mut self.services {
            s.start();
        }
    }

    fn stop_all(&mut self) {
        for s in &mut self.services {
            s.stop();
        }
    }

    fn start_group(&mut self, group: &str) {
        for s in &mut self.services {
            if s.config.group == group {
                s.start();
            }
        }
    }

    fn stop_group(&mut self, group: &str) {
        for s in &mut self.services {
            if s.config.group == group {
                s.stop();
            }
        }
    }

    fn find_service_mut(&mut self, key: &str) -> Option<&mut Service> {
        self.services.iter_mut().find(|s| s.config.key == key)
    }

    fn find_service(&self, key: &str) -> Option<&Service> {
        self.services.iter().find(|s| s.config.key == key)
    }

    fn run_service_action(&mut self, key: &str, command: &str) {
        if let Some(s) = self.find_service_mut(key) {
            s.append_log(format!("[action] Executing: {}", command), LogKind::Launcher);
            let server = s.config.name.clone();
            let cwd = s.config.cwd.clone();
            let env_vars = s.config.env.clone();
            let cmd_str = command.to_string();
            let logs_clone = s.logs.clone();
            launcher_core::runtime_work::spawn(move || {
                let current_dir = if cwd.is_empty() { ".".to_string() } else { cwd };
                #[cfg(target_os = "windows")]
                let mut cmd = std::process::Command::new("cmd.exe");
                #[cfg(target_os = "windows")]
                cmd.args(&["/C", &cmd_str]);

                #[cfg(not(target_os = "windows"))]
                let mut cmd = std::process::Command::new("sh");
                #[cfg(not(target_os = "windows"))]
                cmd.args(&["-c", &cmd_str]);

                cmd.current_dir(&current_dir);
                crate::service::prepare_environment(&mut cmd, &current_dir, &env_vars);

                let result = crate::service::execute_logged_action(&mut cmd, logs_clone.clone(), 3000, Some(&server));
                let (text, kind) = match result {
                    Ok(status) if status.success() => ("[action completed successfully]".to_string(), LogKind::Launcher),
                    Ok(status) => (format!("[action exited with error status {status}]"), LogKind::Warning),
                    Err(error) => (format!("[action error] {error}"), LogKind::Error),
                };
                crate::service::push_log_line(&text, &logs_clone, 3000, kind);
            });
        }
    }
}
