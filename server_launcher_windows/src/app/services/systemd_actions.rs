impl LauncherApp {
    fn load_systemd_unit_files(
        &mut self,
        unit: &str,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
    ) -> (crate::systemd::UnitFilesInfo, bool) {
        let cache_key = format!(
            "{}:{}:{}",
            host_opt.map(|h| h.id.as_str()).unwrap_or("local"),
            unit,
            user_mode
        );
        let cached = self
            .systemd_files_cache
            .lock()
            .ok()
            .and_then(|c| c.get(&cache_key).cloned());
        let in_flight = self
            .systemd_files_in_flight
            .lock()
            .map(|s| s.contains(&cache_key))
            .unwrap_or(false);
        if let Some((info, time)) = cached {
            if time.elapsed() < Duration::from_secs(30) {
                return (info, false);
            }
            if !in_flight {
                self.trigger_systemd_unit_files_fetch(unit, user_mode, host_opt);
            }
            return (info, true);
        }
        if !in_flight {
            self.trigger_systemd_unit_files_fetch(unit, user_mode, host_opt);
        }
        (crate::systemd::UnitFilesInfo::default(), true)
    }

    fn load_systemd_unit_dependencies(
        &mut self,
        unit: &str,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
    ) -> (crate::systemd::UnitDependenciesInfo, bool) {
        let cache_key = format!(
            "{}:{}:{}",
            host_opt.map(|h| h.id.as_str()).unwrap_or("local"),
            unit,
            user_mode
        );
        let cached = self
            .systemd_deps_cache
            .lock()
            .ok()
            .and_then(|c| c.get(&cache_key).cloned());
        let in_flight = self
            .systemd_deps_in_flight
            .lock()
            .map(|s| s.contains(&cache_key))
            .unwrap_or(false);
        if let Some((deps, time)) = cached {
            if time.elapsed() < Duration::from_secs(45) {
                return (deps, false);
            }
            if !in_flight {
                self.trigger_systemd_unit_dependencies_fetch(unit, user_mode, host_opt);
            }
            return (deps, true);
        }
        if !in_flight {
            self.trigger_systemd_unit_dependencies_fetch(unit, user_mode, host_opt);
        }
        (crate::systemd::UnitDependenciesInfo::default(), true)
    }

    fn queue_systemd_action(
        &self,
        action: PendingSudoAction,
        host: Option<&SshRemoteHost>,
        password: Option<Zeroizing<String>>,
    ) {
        let host_lifetime = host.and_then(|host| self.remote_host_lifetime(host));
        if host.is_some() && host_lifetime.is_none() {
            return;
        }
        let key = action.key(host.map(|host| host.id.as_str()));
        if password.is_none()
            && self.sudo_popup.open
            && self
                .sudo_popup
                .pending
                .as_ref()
                .is_some_and(|pending| pending.key(self.sudo_popup.host_id.as_deref()) == key)
        {
            return;
        }
        if password.is_none()
            && matches!(
                action,
                PendingSudoAction::InspectUnit { .. } | PendingSudoAction::QueryEnabled { .. }
            )
            && self
                .service_query_errors
                .get(&key)
                .is_some_and(|time| time.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        if !self
            .systemd_actions_in_flight
            .lock()
            .unwrap()
            .insert(key.clone())
        {
            return;
        }
        let from_popup = password.is_some();
        let host = host.cloned();
        let password = if matches!(action, PendingSudoAction::UnlockSensorAccess) {
            None
        } else {
            password.or_else(|| {
                host.as_ref()
                    .and_then(|host| self.remote_sudo_passwords.get(&host.id).and_then(SudoCache::copy))
                    .or_else(|| host.is_none().then(|| self.local_sudo_password.copy()).flatten())
            })
        };
        let sensor_collector = self.sensors_collector.clone();
        let results = self.systemd_action_results.clone();
        std::thread::spawn(move || {
            let pass = password.as_ref().map(|password| password.as_str()).filter(|password| !password.is_empty());
            let result = match &action {
                PendingSudoAction::UnlockSensorAccess => {
                    if host.is_some() {
                        Err("Protected sensor access applies to the local host only.".into())
                    } else {
                        crate::sensors::read_protected_hardware()
                            .and_then(|data| {
                                sensor_collector
                                    .lock()
                                    .unwrap()
                                    .store_protected_hardware(data)
                            })
                            .map(SystemdActionValue::Message)
                    }
                }
                PendingSudoAction::SetChargeLimit { battery, limit } => {
                    crate::power::set_charge_limit(battery, *limit, host.as_ref(), pass)
                        .map(SystemdActionValue::Message)
                }
                PendingSudoAction::ServiceAction {
                    unit,
                    action,
                    user_mode,
                } => if let Some(host) = &host {
                    control_remote_service(host, unit, action, *user_mode, pass)
                } else {
                    control_local_service(unit, action, *user_mode, pass)
                }
                .map(SystemdActionValue::Message),
                PendingSudoAction::CreateService { def } => if let Some(host) = &host {
                    create_remote_service(host, def, pass)
                } else {
                    create_local_service(def, pass)
                }
                .map(SystemdActionValue::Message),
                PendingSudoAction::SaveUnitFile {
                    path,
                    content,
                    user_mode,
                } => if let Some(host) = &host {
                    crate::systemd::write_remote_unit_file(host, path, content, *user_mode, pass)
                } else {
                    write_local_unit_file(path, content, *user_mode, pass)
                }
                .map(SystemdActionValue::Message),
                PendingSudoAction::CreateDropIn {
                    path,
                    content,
                    user_mode,
                } => if let Some(host) = &host {
                    crate::systemd::create_remote_drop_in(host, path, content, *user_mode, pass)
                } else {
                    crate::systemd::create_local_drop_in(path, content, *user_mode, pass)
                }
                .map(SystemdActionValue::Message),
                PendingSudoAction::DeleteDropIn { path, user_mode } => if let Some(host) = &host {
                    crate::systemd::delete_remote_drop_in(host, path, *user_mode, pass)
                } else {
                    delete_local_drop_in(path, *user_mode, pass)
                }
                .map(SystemdActionValue::Message),
                PendingSudoAction::ReadUnitFile { path, .. } => if let Some(host) = &host {
                    crate::systemd::read_remote_unit_file(host, path, pass)
                } else {
                    crate::systemd::read_local_unit_file(path, pass)
                }
                .map(SystemdActionValue::FileContent),
                PendingSudoAction::ReadJournal { unit, user_mode } => if let Some(host) = &host {
                    fetch_remote_journal(host, unit, *user_mode, 100, pass)
                } else {
                    fetch_local_journal(unit, *user_mode, 100, pass)
                }
                .map(SystemdActionValue::Journal),
                PendingSudoAction::QueryEnabled { unit, user_mode } => if let Some(host) = &host {
                    crate::systemd::is_remote_service_enabled(host, unit, *user_mode)
                } else {
                    crate::systemd::is_local_service_enabled(unit, *user_mode)
                }
                .map(SystemdActionValue::Enabled),
                PendingSudoAction::InspectUnit { unit, user_mode } => if let Some(host) = &host {
                    crate::systemd::get_remote_unit_status(host, unit, *user_mode)
                } else {
                    crate::systemd::get_local_unit_status(unit, *user_mode)
                }
                .map(SystemdActionValue::Status),
            };
            if let Ok(mut results) = results.lock() {
                results.push_back(SystemdActionResult {
                    key,
                    action: Some(action),
                    host_id: host.map(|host| host.id),
                    host_lifetime,
                    from_popup,
                    result,
                });
            }
        });
    }

    fn apply_systemd_results(&mut self) {
        let results: Vec<_> = self
            .systemd_action_results
            .lock()
            .unwrap()
            .drain(..)
            .collect();
        for result in results {
            if result.host_id.as_ref().is_some_and(|id| {
                !self
                    .remote_host_lifetimes
                    .lock()
                    .unwrap()
                    .get(id)
                    .is_some_and(|current| {
                        result
                            .host_lifetime
                            .as_ref()
                            .is_some_and(|token| Arc::ptr_eq(current, token))
                    })
            }) {
                continue;
            }
            self.systemd_actions_in_flight
                .lock()
                .unwrap()
                .remove(&result.key);
            let host = result
                .host_id
                .as_ref()
                .and_then(|id| self.ssh_hosts.iter().find(|host| &host.id == id))
                .cloned();
            let host_key = result.host_id.as_deref().unwrap_or("local");
            let current_host = self.selected_machine == host_key;
            let matching_popup = self.sudo_popup.pending.as_ref().is_some_and(|pending| {
                pending.key(self.sudo_popup.host_id.as_deref()) == result.key
            });
            let Some(action) = result.action else {
                if !current_host { continue; }
                if let Err(error) = result.result {
                    if result.host_id.is_some() {
                        *self.remote_service_action_msg.lock().unwrap() = Some(error);
                    } else {
                        self.service_action_msg = Some(error);
                    }
                }
                continue;
            };
            let action_scope = match &action {
                PendingSudoAction::UnlockSensorAccess
                | PendingSudoAction::SetChargeLimit { .. } => false,
                PendingSudoAction::CreateService { def } => def.is_user,
                PendingSudoAction::ServiceAction { user_mode, .. }
                | PendingSudoAction::SaveUnitFile { user_mode, .. }
                | PendingSudoAction::CreateDropIn { user_mode, .. }
                | PendingSudoAction::DeleteDropIn { user_mode, .. }
                | PendingSudoAction::ReadUnitFile { user_mode, .. }
                | PendingSudoAction::ReadJournal { user_mode, .. }
                | PendingSudoAction::QueryEnabled { user_mode, .. }
                | PendingSudoAction::InspectUnit { user_mode, .. } => *user_mode,
            };
            let current_service = current_host && match &action {
                PendingSudoAction::ServiceAction { unit, .. }
                | PendingSudoAction::ReadJournal { unit, .. }
                | PendingSudoAction::QueryEnabled { unit, .. }
                | PendingSudoAction::InspectUnit { unit, .. } => {
                    self.systemd_selection_host == host_key && self.selected_service.as_ref() == Some(unit)
                }
                _ => true,
            };
            let current_editor = current_host
                && self.systemd_editor_context.as_ref()
                    == Some(&(host_key.to_string(), action_scope));
            match result.result {
                Err(error) => {
                    if matches!(
                        action,
                        PendingSudoAction::InspectUnit { .. }
                            | PendingSudoAction::QueryEnabled { .. }
                    ) {
                        self.service_query_errors
                            .insert(result.key.clone(), Instant::now());
                    }
                    if let PendingSudoAction::ReadUnitFile { path, .. } = &action {
                        self.systemd_file_content_cache
                            .lock()
                            .unwrap()
                            .insert(format!("{}:{}", host_key, path), Err(error.clone()));
                    }
                    if let PendingSudoAction::ReadJournal { unit, user_mode } = &action {
                        let scope = if *user_mode { "user" } else { "system" };
                        if result.host_id.is_some() {
                            self.remote_journal_logs.lock().unwrap().insert(
                                format!("{}:{}:{}", host_key, unit, scope),
                                format!("Error: {}", error),
                            );
                        } else {
                            self.local_journal_logs
                                .lock()
                                .unwrap()
                                .insert(format!("{}:{}", unit, scope), format!("Error: {}", error));
                        }
                    }
                    if current_host && matches!(action, PendingSudoAction::SetChargeLimit { .. }) {
                        self.power_status_msg = Some((error.clone(), true, Instant::now()));
                    }
                    if current_service {
                        self.systemd_file_status_msg = Some((error.clone(), true));
                    }
                    if current_service {
                        if result.host_id.is_some() {
                            *self.remote_service_action_msg.lock().unwrap() =
                                Some(format!("Error: {}", error));
                        } else {
                            self.service_action_msg = Some(format!("Error: {}", error));
                        }
                    }
                    if (!cfg!(windows) || result.host_id.is_some())
                        && !matches!(action, PendingSudoAction::UnlockSensorAccess)
                        && crate::systemd::needs_sudo_password(&error)
                    {
                        if let Some(id) = &result.host_id {
                            self.remote_sudo_passwords.remove(id);
                        } else {
                            self.local_sudo_password.clear();
                        }
                        if (!result.from_popup || matching_popup)
                            && (!self.sudo_popup.open || matching_popup)
                        {
                            self.sudo_popup.open = true;
                            self.sudo_popup.pending = Some(action.authenticated_retry(&error));
                            self.sudo_popup.host_id = result.host_id;
                            self.sudo_popup.password_input.clear();
                            self.sudo_popup.error = result.from_popup.then_some(error);
                            self.sudo_popup.just_opened = true;
                        }
                    } else if matching_popup
                        && matches!(action, PendingSudoAction::UnlockSensorAccess)
                    {
                        self.sudo_popup.error = Some(error);
                        self.sudo_popup.password_input.clear();
                    } else if matching_popup {
                        self.sudo_popup.open = false;
                        self.sudo_popup.pending = None;
                        self.sudo_popup.password_input.clear();
                    }
                }
                Ok(value) => {
                    self.service_query_errors.remove(&result.key);
                    if matching_popup {
                        self.sudo_popup.open = false;
                        self.sudo_popup.pending = None;
                        self.sudo_popup.password_input.clear();
                        self.sudo_popup.error = None;
                    }
                    match value {
                        SystemdActionValue::FileContent(content) => {
                            if let PendingSudoAction::ReadUnitFile { path, .. } = &action {
                                self.systemd_file_content_cache
                                    .lock()
                                    .unwrap()
                                    .insert(format!("{}:{}", host_key, path), Ok(content.clone()));
                                if current_editor
                                    && self.systemd_selected_file.as_deref() == Some(path)
                                    && self.systemd_file_content == self.systemd_file_original
                                {
                                    self.systemd_file_content = content.clone();
                                    self.systemd_file_original = content;
                                    self.systemd_file_status_msg = None;
                                }
                            }
                        }
                        SystemdActionValue::Journal(logs) => {
                            if let PendingSudoAction::ReadJournal { unit, user_mode } = &action {
                                let scope = if *user_mode { "user" } else { "system" };
                                if result.host_id.is_some() {
                                    self.remote_journal_logs
                                        .lock()
                                        .unwrap()
                                        .insert(format!("{}:{}:{}", host_key, unit, scope), logs);
                                } else {
                                    self.local_journal_logs
                                        .lock()
                                        .unwrap()
                                        .insert(format!("{}:{}", unit, scope), logs);
                                }
                            }
                        }
                        SystemdActionValue::Enabled(enabled) => {
                            if let PendingSudoAction::QueryEnabled { unit, user_mode } = &action {
                                self.service_enabled_cache.insert(
                                    format!(
                                        "{}:{}:{}",
                                        host_key,
                                        unit,
                                        if *user_mode { "user" } else { "system" }
                                    ),
                                    (enabled, Instant::now()),
                                );
                            }
                        }
                        SystemdActionValue::Status(service) => {
                            self.service_details_cache.insert(
                                format!("{}:{}:{}", host_key, service.name, service.is_user),
                                (service, Instant::now()),
                            );
                        }
                        SystemdActionValue::Message(message) => {
                            if current_service {
                                if result.host_id.is_some() {
                                    *self.remote_service_action_msg.lock().unwrap() =
                                        Some(message.clone());
                                } else {
                                    self.service_action_msg = Some(message.clone());
                                }
                            }
                            let mut refresh = None;
                            match &action {
                                PendingSudoAction::UnlockSensorAccess => {
                                    self.trigger_local_sensors_query(false, None)
                                }
                                PendingSudoAction::SetChargeLimit { .. } => {
                                    if current_host {
                                        self.power_status_msg =
                                            Some((message.clone(), false, Instant::now()));
                                        if let Some(host) = host.clone() {
                                            self.trigger_remote_sensors_query(host);
                                        } else {
                                            self.trigger_local_sensors_query(false, None);
                                        }
                                    }
                                }
                                PendingSudoAction::ServiceAction {
                                    unit, user_mode, ..
                                } => {
                                    refresh = Some((unit.clone(), *user_mode));
                                }
                                PendingSudoAction::CreateService { def } => {
                                    if let Ok(unit) = crate::systemd::service_unit_name(def) {
                                        refresh = Some((unit, def.is_user));
                                    }
                                }
                                PendingSudoAction::SaveUnitFile { path, content, .. }
                                | PendingSudoAction::CreateDropIn { path, content, .. } => {
                                    self.systemd_file_content_cache.lock().unwrap().insert(
                                        format!("{}:{}", host_key, path),
                                        Ok(content.clone()),
                                    );
                                    if current_editor {
                                        if matches!(action, PendingSudoAction::CreateDropIn { .. })
                                            && self.systemd_file_content
                                                == self.systemd_file_original
                                            && self.selected_service.as_ref().is_some_and(|unit| {
                                                path.contains(&format!("/{}.d/", unit))
                                            })
                                        {
                                            self.systemd_selected_file = Some(path.clone());
                                            self.systemd_file_content = content.clone();
                                            self.systemd_new_dropin_open = false;
                                        }
                                        if self.systemd_selected_file.as_deref() == Some(path) {
                                            self.systemd_file_original = content.clone();
                                        }
                                        self.systemd_file_status_msg =
                                            Some((message.clone(), false));
                                    }
                                    self.systemd_files_cache.lock().unwrap().clear();
                                }
                                PendingSudoAction::DeleteDropIn { path, .. } => {
                                    self.systemd_file_content_cache
                                        .lock()
                                        .unwrap()
                                        .remove(&format!("{}:{}", host_key, path));
                                    self.systemd_files_cache.lock().unwrap().clear();
                                    if current_editor
                                        && self.systemd_selected_file.as_deref() == Some(path)
                                    {
                                        self.systemd_selected_file = None;
                                        self.systemd_file_content.clear();
                                        self.systemd_file_original.clear();
                                        self.systemd_file_status_msg =
                                            Some((message.clone(), false));
                                    }
                                }
                                _ => {}
                            }
                            if let Some((unit, user_mode)) =
                                refresh.filter(|_| result.host_id.is_none() || host.is_some())
                            {
                                self.service_enabled_cache.remove(&format!(
                                    "{}:{}:{}",
                                    host_key,
                                    unit,
                                    if user_mode { "user" } else { "system" }
                                ));
                                self.service_details_cache
                                    .remove(&format!("{}:{}:{}", host_key, unit, user_mode));
                                if let Some(host) = &host {
                                    self.trigger_remote_services_list(host, user_mode);
                                } else if result.host_id.is_none() {
                                    self.trigger_local_services_list(user_mode);
                                }
                                self.queue_systemd_action(
                                    PendingSudoAction::InspectUnit {
                                        unit: unit.clone(),
                                        user_mode,
                                    },
                                    host.as_ref(),
                                    None,
                                );
                                self.queue_systemd_action(
                                    PendingSudoAction::ReadJournal { unit, user_mode },
                                    host.as_ref(),
                                    None,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn execute_pending_sudo_action(&mut self, action: PendingSudoAction) {
        let host = self
            .sudo_popup
            .host_id
            .as_ref()
            .and_then(|id| self.ssh_hosts.iter().find(|host| &host.id == id))
            .cloned();
        if self.sudo_popup.host_id.is_some() && host.is_none() {
            self.sudo_popup.error =
                Some("The original remote host is no longer configured.".into());
            return;
        }
        let password = Zeroizing::new(self.sudo_popup.password_input.clone());
        if password.is_empty() {
            self.sudo_popup.error = Some("Enter the sudo password for this host.".into());
            return;
        }
        if self.sudo_popup.remember_password {
            if let Some(host) = &host {
                self.remote_sudo_passwords
                    .entry(host.id.clone()).or_default().remember(&password);
            } else {
                self.local_sudo_password.remember(&password);
            }
        }
        self.queue_systemd_action(action, host.as_ref(), Some(password));
    }
}
