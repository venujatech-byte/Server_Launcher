impl LauncherApp {
    fn trigger_remote_services_list(&self, host: &SshRemoteHost, user_mode: bool) {
        let Some(lifetime) = self.remote_host_lifetime(host) else {
            return;
        };
        let key = format!("{}:{}", host.id, if user_mode { "user" } else { "system" });
        {
            let mut in_flight = self.remote_services_in_flight.lock().unwrap();
            if in_flight.contains(&key) {
                return;
            }
            in_flight.insert(key.clone());
        }

        let host_clone = host.clone();
        let key_clone = key.clone();
        let services_arc = self.remote_services.clone();
        let in_flight_arc = self.remote_services_in_flight.clone();
        let errors_arc = self.remote_services_errors.clone();
        let lifetimes_arc = self.remote_host_lifetimes.clone();

        std::thread::spawn(move || {
            let result = list_remote_services(&host_clone, user_mode);
            let lifetimes = lifetimes_arc.lock().unwrap();
            if !remote_host_lifetime_matches(&lifetimes, &host_clone.id, &lifetime) {
                return;
            }
            match result {
                Ok(services) => {
                    if let Ok(mut map) = services_arc.lock() {
                        map.insert(key_clone.clone(), services);
                    }
                    if let Ok(mut errs) = errors_arc.lock() {
                        errs.remove(&key_clone);
                    }
                }
                Err(err) => {
                    if let Ok(mut errs) = errors_arc.lock() {
                        errs.insert(key_clone.clone(), err);
                    }
                    if let Ok(mut map) = services_arc.lock() {
                        map.entry(key_clone.clone()).or_insert_with(Vec::new);
                    }
                }
            }
            if let Ok(mut in_flight) = in_flight_arc.lock() {
                in_flight.remove(&key_clone);
            }
        });
    }

    pub fn trigger_remote_journal_fetch(&self, host: &SshRemoteHost, unit: &str, user_mode: bool) {
        self.queue_systemd_action(
            PendingSudoAction::ReadJournal {
                unit: unit.to_string(),
                user_mode,
            },
            Some(host),
            None,
        );
    }

    pub fn trigger_local_services_list(&self, user_mode: bool) {
        {
            let mut in_flight = self.local_services_in_flight.lock().unwrap();
            if in_flight.contains(&user_mode) {
                return;
            }
            in_flight.insert(user_mode);
        }

        let cache_arc = self.local_services_cache.clone();
        let in_flight_arc = self.local_services_in_flight.clone();

        let results = self.systemd_action_results.clone();
        std::thread::spawn(move || {
            match list_local_services(user_mode) {
                Ok(services) => {
                    cache_arc.lock().unwrap().insert(user_mode, services);
                }
                Err(error) => {
                    results.lock().unwrap().push_back(SystemdActionResult {
                        key: String::new(),
                        action: None,
                        host_id: None,
                        host_lifetime: None,
                        from_popup: false,
                        result: Err(error),
                    });
                }
            }
            if let Ok(mut in_flight) = in_flight_arc.lock() {
                in_flight.remove(&user_mode);
            }
        });
    }

    pub fn trigger_local_journal_fetch(&self, unit: &str, user_mode: bool) {
        self.queue_systemd_action(
            PendingSudoAction::ReadJournal {
                unit: unit.to_string(),
                user_mode,
            },
            None,
            None,
        );
    }

    pub fn trigger_systemd_unit_files_fetch(
        &self,
        unit: &str,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
    ) {
        let host_lifetime = host_opt.and_then(|host| self.remote_host_lifetime(host));
        if host_opt.is_some() && host_lifetime.is_none() {
            return;
        }
        let cache_key = format!(
            "{}:{}:{}",
            host_opt.map(|h| h.id.as_str()).unwrap_or("local"),
            unit,
            user_mode
        );
        {
            let mut in_flight = self.systemd_files_in_flight.lock().unwrap();
            if in_flight.contains(&cache_key) {
                return;
            }
            in_flight.insert(cache_key.clone());
        }

        let unit_clone = unit.to_string();
        let host_clone = host_opt.cloned();
        let cache_key_clone = cache_key.clone();
        let files_arc = self.systemd_files_cache.clone();
        let in_flight_arc = self.systemd_files_in_flight.clone();
        let lifetimes_arc = self.remote_host_lifetimes.clone();

        let results = self.systemd_action_results.clone();
        std::thread::spawn(move || {
            let info = if let Some(host) = &host_clone {
                crate::systemd::get_remote_unit_files(host, &unit_clone, user_mode)
            } else {
                crate::systemd::get_local_unit_files(&unit_clone, user_mode)
            };
            let info = match info {
                Ok(value) => value,
                Err(error) => {
                    results.lock().unwrap().push_back(SystemdActionResult {
                        key: String::new(),
                        action: None,
                        host_id: host_clone.as_ref().map(|host| host.id.clone()),
                        host_lifetime: host_lifetime.clone(),
                        from_popup: false,
                        result: Err(error),
                    });
                    Default::default()
                }
            };
            let lifetimes = lifetimes_arc.lock().unwrap();
            if host_clone.as_ref().is_some_and(|host| {
                !lifetimes.get(&host.id).is_some_and(|current| {
                    host_lifetime
                        .as_ref()
                        .is_some_and(|token| Arc::ptr_eq(current, token))
                })
            }) {
                return;
            }
            if let Ok(mut map) = files_arc.lock() {
                map.insert(cache_key_clone.clone(), (info, Instant::now()));
            }
            if let Ok(mut in_flight) = in_flight_arc.lock() {
                in_flight.remove(&cache_key_clone);
            }
        });
    }

    pub fn trigger_systemd_file_read(
        &self,
        path: &str,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
    ) {
        self.queue_systemd_action(
            PendingSudoAction::ReadUnitFile {
                path: path.to_string(),
                user_mode,
            },
            host_opt,
            None,
        );
    }

    pub fn trigger_systemd_unit_dependencies_fetch(
        &self,
        unit: &str,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
    ) {
        let host_lifetime = host_opt.and_then(|host| self.remote_host_lifetime(host));
        if host_opt.is_some() && host_lifetime.is_none() {
            return;
        }
        let cache_key = format!(
            "{}:{}:{}",
            host_opt.map(|h| h.id.as_str()).unwrap_or("local"),
            unit,
            user_mode
        );
        {
            let mut in_flight = self.systemd_deps_in_flight.lock().unwrap();
            if in_flight.contains(&cache_key) {
                return;
            }
            in_flight.insert(cache_key.clone());
        }

        let unit_clone = unit.to_string();
        let host_clone = host_opt.cloned();
        let cache_key_clone = cache_key.clone();
        let deps_arc = self.systemd_deps_cache.clone();
        let in_flight_arc = self.systemd_deps_in_flight.clone();
        let lifetimes_arc = self.remote_host_lifetimes.clone();

        let results = self.systemd_action_results.clone();
        std::thread::spawn(move || {
            let deps = if let Some(host) = &host_clone {
                crate::systemd::get_remote_unit_dependencies(host, &unit_clone, user_mode)
            } else {
                crate::systemd::get_local_unit_dependencies(&unit_clone, user_mode)
            };
            let deps = match deps {
                Ok(value) => value,
                Err(error) => {
                    results.lock().unwrap().push_back(SystemdActionResult {
                        key: String::new(),
                        action: None,
                        host_id: host_clone.as_ref().map(|host| host.id.clone()),
                        host_lifetime: host_lifetime.clone(),
                        from_popup: false,
                        result: Err(error),
                    });
                    Default::default()
                }
            };
            let lifetimes = lifetimes_arc.lock().unwrap();
            if host_clone.as_ref().is_some_and(|host| {
                !lifetimes.get(&host.id).is_some_and(|current| {
                    host_lifetime
                        .as_ref()
                        .is_some_and(|token| Arc::ptr_eq(current, token))
                })
            }) {
                return;
            }
            if let Ok(mut map) = deps_arc.lock() {
                map.insert(cache_key_clone.clone(), (deps, Instant::now()));
            }
            if let Ok(mut in_flight) = in_flight_arc.lock() {
                in_flight.remove(&cache_key_clone);
            }
        });
    }

    pub fn select_systemd_unit(
        &mut self,
        unit: &str,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
    ) {
        if self.systemd_file_content != self.systemd_file_original {
            self.systemd_file_status_msg = Some((
                "Save or revert the current unit file before selecting another unit.".into(),
                true,
            ));
            return;
        }
        self.selected_service = Some(unit.to_string());
        self.queue_systemd_action(
            PendingSudoAction::InspectUnit {
                unit: unit.to_string(),
                user_mode,
            },
            host_opt,
            None,
        );
        self.service_action_msg = None;
        *self.remote_service_action_msg.lock().unwrap() = None;
        self.systemd_selected_file = None;
        self.systemd_file_content.clear();
        self.systemd_file_original.clear();
        self.systemd_file_status_msg = None;
        self.last_journal_refresh = Instant::now();

        // 1. Asynchronously fetch journalctl logs
        if let Some(host) = host_opt {
            self.trigger_remote_journal_fetch(host, unit, user_mode);
        } else {
            self.trigger_local_journal_fetch(unit, user_mode);
        }

        // 2. Pre-fetch unit files & dependencies in the background for zero-lag tab switches!
        if !cfg!(windows) || host_opt.is_some() {
            self.trigger_systemd_unit_files_fetch(unit, user_mode, host_opt);
        }
        self.trigger_systemd_unit_dependencies_fetch(unit, user_mode, host_opt);
    }

    fn get_or_query_service_enabled(
        &mut self,
        unit: &str,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
    ) -> Option<bool> {
        let key = format!(
            "{}:{}:{}",
            host_opt.map(|host| host.id.as_str()).unwrap_or("local"),
            unit,
            if user_mode { "user" } else { "system" }
        );
        let cached = self.service_enabled_cache.get(&key).copied();
        if cached.is_none_or(|(_, time)| time.elapsed() >= Duration::from_secs(6)) {
            self.queue_systemd_action(
                PendingSudoAction::QueryEnabled {
                    unit: unit.to_string(),
                    user_mode,
                },
                host_opt,
                None,
            );
        }
        cached.map(|(enabled, _)| enabled)
    }
}
