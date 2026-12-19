impl LauncherApp {
    // ═════════════════════════════════════════════════════════════════════════
    // SCRIPTS TAB: Left Sidebar (List & Create) + Right Console Output
    // ═════════════════════════════════════════════════════════════════════════
    fn request_run_script(&mut self, script: &CustomScript, host_id: Option<String>) {
        self.selected_script_id = Some(script.id.clone());
        let needs_sudo = script_requires_sudo(&script.script);

        if needs_sudo {
            if let Some(ref hid) = host_id {
                if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == *hid).cloned() {
                    if !host.password.trim().is_empty() {
                        self.start_script_execution(script, Some(hid), Some(&host.password));
                    } else if host.credential_ref.is_some() && self.legacy_settings_mode().is_ok_and(|legacy| !legacy) {
                        self.start_script_execution(script, Some(hid), None);
                    } else {
                        self.sudo_modal.open_for_script(script.clone(), Some(&host));
                    }
                } else {
                    self.start_script_execution(script, host_id.as_deref(), None);
                }
            } else {
                if check_local_sudo_needs_password() {
                    self.sudo_modal.open_for_script(script.clone(), None);
                } else {
                    self.start_script_execution(script, None, None);
                }
            }
        } else {
            self.start_script_execution(script, host_id.as_deref(), None);
        }
    }

    fn start_script_execution(
        &mut self,
        script: &CustomScript,
        host_id: Option<&str>,
        sudo_password: Option<&str>,
    ) {
        let mut exec = self
            .script_executions
            .remove(&script.id)
            .unwrap_or_else(|| ScriptExecution::new(script.id.clone()));

        if let Some(hid) = host_id {
            if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == hid).cloned() {
                execute_remote_script(&host, script, &mut exec, sudo_password);
            }
        } else {
            execute_local_script(script, &mut exec, sudo_password);
        }
        self.script_executions.insert(script.id.clone(), exec);
    }
}
