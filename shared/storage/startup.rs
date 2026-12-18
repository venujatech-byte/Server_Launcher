pub(crate) struct StartupSettings {
    path: PathBuf,
    config: ConfigFile,
    load_error: Option<String>,
    #[cfg(target_os = "linux")]
    storage: AppSettingsStorage,
}

impl StartupSettings {
    pub(crate) fn open_legacy() -> Self {
        let path = ConfigFile::default_path();
        let (config, load_error) = match ConfigFile::try_load_from_file(&path) {
            Ok(config) => (config, None),
            Err(error) => (ConfigFile::default(), Some(error)),
        };
        Self {
            path,
            config,
            load_error,
            #[cfg(target_os = "linux")]
            storage: AppSettingsStorage::Legacy(None),
        }
    }

    // Unrouted until main and independent plaintext/credential helpers all
    // participate. The future resolver supplies the matching sidecar path;
    // that path is never used to persist this protected settings variant.
    #[cfg(target_os = "linux")]
    #[allow(dead_code)]
    pub(crate) fn from_protected(
        sidecar_path: PathBuf,
        mut protected: Box<ProtectedStartup>,
    ) -> Result<Self, String> {
        let config = protected.config().ok_or(PROTECTED_REOPEN)?.clone();
        protected.enable_runtime_credentials();
        launcher_core::runtime_work::track_desktop_session();
        Ok(Self {
            path: sidecar_path,
            config,
            load_error: None,
            storage: AppSettingsStorage::Protected(protected),
        })
    }

    pub(crate) fn theme(&self) -> ThemeMode {
        runtime_settings::RuntimeSettings::load(&self.config).theme
    }

    fn start_logging(&self) {
        let logs_dir = self.path.parent().unwrap_or_else(|| std::path::Path::new(".")).join("logs");
        #[cfg(target_os = "linux")]
        let logs_dir = std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from)
                .filter(|path| path.is_absolute()).map(|path| path.join(".local/share")))
            .map_or(logs_dir, |path| path.join("server-launcher/logs"));
        crate::launcher_logs::init(logs_dir, self.config.logs);
        crate::launcher_logs::record(
            crate::launcher_logs::Level::Info, crate::launcher_logs::Source::Launcher, None,
            "Server Launcher started",
        );
        if let Some(error) = &self.load_error {
            crate::launcher_logs::record(crate::launcher_logs::Level::Error, crate::launcher_logs::Source::Launcher, None, error);
        } else {
            crate::launcher_logs::record(crate::launcher_logs::Level::Info, crate::launcher_logs::Source::Launcher, None, "Loaded launcher configuration");
        }
    }
}

impl LauncherApp {
    fn start_configured_services(servers: Vec<crate::config::ServerConfig>, autostart: bool) -> (Vec<Service>, bool) {
        let mut services: Vec<_> = servers.into_iter().map(Service::new).collect();
        // 🚀 Detect previously running servers and reconnect by verified process identity.
        crate::service::reconnect_services(&mut services);
        for service in &mut services {
            if service.state == ServiceState::Stopped && service.config.autostart {
                service.start();
            }
        }

        // 🚀 App autostart check and synchronization with system
        let sys_autostart = crate::autostart::is_app_autostart_enabled();
        let app_autostart = autostart || sys_autostart;
        if autostart && !sys_autostart {
            let _ = crate::autostart::set_app_autostart(true);
        }
        (services, app_autostart)
    }

    fn load_saved_passwords(ssh_hosts: &mut [SshRemoteHost]) -> Option<(String, bool, Instant)> {
        let mut credential_warning = None;
        for host in ssh_hosts {
            if host.password.is_empty() {
                if let Some(reference) = &host.credential_ref {
                    match crate::ssh_credentials::load(reference, &crate::ssh_credentials::binding(host)) {
                        Ok(password) => host.password = password,
                        Err(error) => credential_warning = Some((format!("Could not unlock the SSH credential for {}: {error}", host.name), true, Instant::now())),
                    }
                }
            }
        }
        credential_warning
    }

    fn start_configured_scripts(scripts: &[CustomScript]) -> HashMap<String, ScriptExecution> {
        let mut script_executions = HashMap::new();
        for sc in scripts {
            if sc.autostart && sc.host_id.is_none() {
                let mut exec = ScriptExecution::new(sc.id.clone());
                execute_local_script(sc, &mut exec, None);
                script_executions.insert(sc.id.clone(), exec);
            }
        }
        script_executions
    }
}
