impl LauncherApp {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, settings: StartupSettings) -> Self {
        #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
        let startup_effects = settings.storage.is_legacy();
        #[cfg(not(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions)))]
        let startup_effects = true;
        if startup_effects {
            settings.start_logging();
        }
        let StartupSettings {
            path: config_path,
            config: config_file,
            load_error: config_load_error,
            #[cfg(target_os = "linux")]
            storage: settings_storage,
        } = settings;
        let runtime = runtime_settings::RuntimeSettings::load(&config_file);
        let (services, app_autostart) = if startup_effects {
            // An imported preference must not install an OS login entry.
            // Start configured services only after successful authentication.
            #[cfg(target_os = "linux")]
            if !settings_storage.is_legacy() {
                let (services, _) = Self::start_configured_services(config_file.servers, false);
                (services, config_file.app_autostart)
            } else {
                Self::start_configured_services(config_file.servers, config_file.app_autostart)
            }
            #[cfg(not(target_os = "linux"))]
            Self::start_configured_services(config_file.servers, config_file.app_autostart)
        } else {
            (Vec::new(), false)
        };

        let scanner = SystemPortScanner::new();
        if startup_effects {
            scanner.trigger_scan();
        }

        let icon_texture = {
            let png_bytes = include_bytes!("../../assets/icon_96.png");
            if let Ok(img) = image::load_from_memory(png_bytes) {
                let rgba = img.to_rgba8();
                let (w, h) = (rgba.width() as usize, rgba.height() as usize);
                let color_image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba.into_raw());
                Some(cc.egui_ctx.load_texture(
                    "app_header_icon",
                    color_image,
                    egui::TextureOptions {
                        magnification: egui::TextureFilter::Linear,
                        minification: egui::TextureFilter::Linear,
                        wrap_mode: egui::TextureWrapMode::ClampToEdge,
                        mipmap_mode: Some(egui::TextureFilter::Linear),
                    },
                ))
            } else {
                None
            }
        };

        let selected_machine = "local".to_string();
        let mut ssh_hosts = config_file.ssh_hosts;
        let (apps_manager, remote_apps_managers) = crate::apps::package_history::restore_endpoints(
            config_file.package_downloads, crate::apps::AppsManagerState::with_downloads,
        );
        #[cfg(target_os = "linux")]
        let legacy_credentials = settings_storage.is_legacy();
        #[cfg(not(target_os = "linux"))]
        let legacy_credentials = true;
        let credential_warning = if legacy_credentials {
            Self::load_saved_passwords(&mut ssh_hosts)
        } else {
            None
        };
        let saved_host_credential_refs = ssh_hosts.iter().flat_map(crate::remote_desktop::credentials::references).cloned().collect();
        let migrate_credentials = legacy_credentials
            && ssh_hosts.iter().any(|host| !host.password.is_empty() && host.credential_ref.is_none());
        let adb_devices = config_file.adb_devices;
        let scripts = config_file.scripts;
        let saved_commands = config_file.saved_commands;
        let ssh_host_modal = SshHostModalState::default();
        let remote_listeners = Arc::new(Mutex::new(HashMap::new()));
        let remote_scanning = Arc::default();
        let remote_terminal_logs = Arc::new(Mutex::new(HashMap::new()));
        let remote_terminal_inputs = HashMap::new();
        let remote_connection_status = Arc::new(Mutex::new(HashMap::new()));
        let remote_connecting = Arc::new(Mutex::new(BTreeSet::new()));
        let theme = runtime.theme;
        let custom_accent_color = config_file.accent_color.clone();

        let script_executions = if startup_effects {
            Self::start_configured_scripts(&scripts)
        } else {
            HashMap::new()
        };

        let cpu_tdp_profile = if startup_effects {
            crate::power::detect_cpu_tdp_capability()
        } else {
            crate::power::CpuTdpProfile::default()
        };

        let mut app = Self {
            active_sidebar_tab: SidebarTab::Servers,
            sidebar_tab_machine: "local".into(),
            machine_sidebar_tabs: HashMap::new(),
            scripts,
            saved_commands,
            command_catalog_view: None,
            config_path,
            config_load_error: config_load_error.clone(),
            config_extra: config_file.extra,
            services,
            active_tab: "overview".to_string(),
            server_tab_order: config_file.server_tab_order,
            active_group_filter: "All".to_string(),
            lan_ip: if startup_effects { get_lan_ip() } else { "127.0.0.1".to_owned() },
            sys: System::new(),
            scanner,
            last_poll: Instant::now() - std::time::Duration::from_secs(2),
            add_edit_modal: AddEditModalState::default(),
            palette_modal: CommandPaletteState::default(),
            search_queries: HashMap::new(),
            search_open: HashMap::new(),
            filter_lines: HashMap::new(),
            input_texts: HashMap::new(),
            input_histories: HashMap::new(),
            history_indices: HashMap::new(),
            stopped_external: HashMap::new(),
            overview_search_query: String::new(),
            focus_overview_search: false,
            autocomplete_selected: 0,
            expanded_listeners: BTreeSet::new(),
            expanded_server_cards: BTreeSet::new(),
            icon_texture,
            show_other_process_metrics: false,
            other_metrics: HashMap::new(),
            last_other_poll: Instant::now(),
            open_inline_terminals: BTreeSet::new(),
            inline_terminal_sessions: HashMap::new(),
            inline_terminal_inputs: HashMap::new(),
            selected_machine,
            ssh_hosts,
            remote_host_lifetimes: Arc::new(Mutex::new(HashMap::new())),
            saved_host_credential_refs,
            ssh_host_modal,
            #[cfg(target_os = "linux")]
            saved_password_reveal: Default::default(),
            desktop_sessions: Default::default(),
            #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
            lab_rdp_trust: None,
            remote_listeners,
            remote_scanning,
            remote_terminal_logs,
            remote_command_activity: Arc::default(),
            ssh_idle: config_file.ssh_idle,
            ssh_probe_timeouts: config_file.ssh_probe_timeouts,
            remote_desktop_settings: config_file.remote_desktop,
            remote_terminal_inputs,
            remote_connection_status,
            remote_connecting,
            remote_stopped_servers: Arc::new(Mutex::new(HashMap::new())),
            remote_start_server_modal: RemoteStartServerModalState::default(),
            remote_reboot_modal: RemoteRebootModalState::default(),
            remote_shutdown_modal: RemoteShutdownModalState::default(),
            theme,
            custom_accent_color: custom_accent_color.clone(),
            settings_active_tab: SettingsTab::default(),
            settings_custom_hex_input: custom_accent_color.unwrap_or_else(|| "#3584e4".to_string()),
            last_applied_palette: None,
            app_autostart,
            auto_scroll: HashMap::new(),
            proc_info_cache: HashMap::new(),
            remote_search_query: HashMap::new(),
            tray: Default::default(),
            close_confirm_open: false,
            close_confirmed: false,
            close_waiting_for_ssh_commands: false,
            #[cfg(target_os = "linux")]
            cold_close: cold_close::State::default(),

            script_executions,
            script_modal: ScriptModalState::default(),
            sudo_modal: SudoModalState::default(),
            selected_script_id: None,
            script_search_query: String::new(),

            command_modal: CommandModalState::default(),
            local_terminal: TerminalSession::default(),
            remote_terminals: HashMap::new(),
            saved_command_search: String::new(),
            saved_command_category: "All".to_string(),
            saved_command_status_msg: None,

            systemd_modal: NewServiceModalState::default(),
            local_services: Vec::new(),
            local_services_user: true,
            local_services_loaded: false,
            local_services_cache: Arc::new(Mutex::new(HashMap::new())),
            local_services_in_flight: Arc::new(Mutex::new(HashSet::new())),
            remote_services: Arc::new(Mutex::new(HashMap::new())),
            remote_services_in_flight: Arc::new(Mutex::new(HashSet::new())),
            remote_services_errors: Arc::new(Mutex::new(HashMap::new())),
            remote_services_user: HashMap::new(),
            selected_service: None,
            systemd_selection_host: "local".into(),
            systemd_host_selections: HashMap::new(),
            local_journal_logs: Arc::new(Mutex::new(HashMap::new())),
            remote_journal_logs: Arc::new(Mutex::new(HashMap::new())),
            systemd_actions_in_flight: Arc::new(Mutex::new(HashSet::new())),
            systemd_action_results: Arc::new(Mutex::new(VecDeque::new())),
            remote_sudo_passwords: HashMap::new(),
            service_details_cache: HashMap::new(),
            service_query_errors: HashMap::new(),
            remote_service_action_msg: Arc::new(Mutex::new(None)),
            service_search_query: String::new(),
            service_action_msg: None,
            service_enabled_cache: HashMap::new(),
            journal_refresh_interval: runtime.journal_refresh_interval,
            last_journal_refresh: Instant::now(),

            systemd_tab: SystemdTab::Status,
            systemd_files_cache: Arc::new(Mutex::new(HashMap::new())),
            systemd_files_in_flight: Arc::new(Mutex::new(HashSet::new())),
            systemd_file_content_cache: Arc::new(Mutex::new(HashMap::new())),
            systemd_selected_file: None,
            systemd_file_content: String::new(),
            systemd_file_original: String::new(),
            systemd_editor_context: None,
            systemd_file_status_msg: None,
            systemd_new_dropin_open: false,
            systemd_new_dropin_name: "override.conf".to_string(),
            systemd_new_dropin_template: 0,
            systemd_new_dropin_content: "[Service]\n".into(),
            systemd_deps_cache: Arc::new(Mutex::new(HashMap::new())),
            systemd_deps_in_flight: Arc::new(Mutex::new(HashSet::new())),
            systemd_deps_history: Vec::new(),
            systemd_deps_filter: String::new(),
            systemd_deps_view_mode: 0,

            sensors_collector: Arc::new(Mutex::new(crate::sensors::SystemSensorsCollector::with_initial_probe(startup_effects))),
            sensors_in_flight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            sensors_shared_snapshot: Arc::new(Mutex::new(Arc::new(crate::sensors::SystemSensorsSnapshot::default()))),
            sensors_snapshot: Arc::new(crate::sensors::SystemSensorsSnapshot::default()),
            sensors_refresh_interval: 1,
            sensors_permission_answered: false,
            sensors_permission_error: None,
            sensors_refresh_after_grant: false,
            last_sensors_refresh: Instant::now() - Duration::from_secs(10),
            remote_sensors_snapshots: Arc::new(Mutex::new(HashMap::new())),
            remote_sensors_in_flight: Arc::new(Mutex::new(HashSet::new())),
            remote_sensors_last_fetch: Arc::new(Mutex::new(HashMap::new())),
            remote_sensors_errors: Arc::new(Mutex::new(HashMap::new())),
            remote_bluetooth_snapshots: Arc::new(Mutex::new(HashMap::new())),
            remote_bluetooth_in_flight: Arc::new(Mutex::new(HashSet::new())),
            remote_bluetooth_last_fetch: Arc::new(Mutex::new(HashMap::new())),
            sensors_search_query: String::new(),
            sensors_category_filter: "All".to_string(),
            sensors_top_apps_sort: "cpu".to_string(),
            sensors_top_apps_sort_desc: true,
            sensors_top_apps_group_by_app: true,
            sensors_top_apps_expanded_groups: HashSet::new(),
            sensors_top_apps_selected_pid: None,
            sensors_top_apps_selected_start: None,
            sensors_top_apps_normalize_cpu: true,
            sensors_top_apps_status_msg: None,
            remote_process_results: Arc::new(Mutex::new(VecDeque::new())),
            sensors_subtab: SensorsSubTab::Overview,
            sensors_top_apps_visited: false,
            sensors_top_apps_section_apps_expanded: true,
            sensors_top_apps_section_bg_expanded: true,
            current_sensors_host: None,
            cpu_history: VecDeque::with_capacity(60),
            cpu_core_histories: Vec::new(),
            cpu_peak_usage: 0.0,
            ram_history: VecDeque::with_capacity(60),
            disk_write_history: VecDeque::with_capacity(60),
            disk_read_history: VecDeque::with_capacity(60),
            net_tx_history: VecDeque::with_capacity(60),
            net_rx_history: VecDeque::with_capacity(60),
            net_peak_mb: 0.0,
            gpu_mode: 1, // Balanced
            selected_gpu_idx: 0,
            selected_disk_idx: 0,
            per_disk_write_history: std::collections::HashMap::new(),
            per_disk_read_history: std::collections::HashMap::new(),
            last_telemetry_sample: None,
            power_ceiling: 80.0,
            cpu_tdp_profile,
            bt_radio_on: false,
            bt_discoverable: false,
            bluetooth_snapshot: Arc::new(Mutex::new(crate::bluetooth::BluetoothSnapshot::default())),
            bluetooth_in_flight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            bluetooth_scanning: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            bluetooth_last_query: Instant::now() - std::time::Duration::from_secs(10), // trigger immediately
            wifi_snapshot: Arc::new(Mutex::new(crate::wifi::WifiSnapshot::default())),
            wifi_selected_interface: None,
            wifi_in_flight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            wifi_last_query: Instant::now() - std::time::Duration::from_secs(10), // trigger immediately
            wifi_status_msg: None,
            wifi_action_in_flight: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            wifi_action_results: Arc::new(Mutex::new(VecDeque::new())),
            power_status_msg: None,
            sensors_cached_apps_groups: Vec::new(),
            sensors_cached_bg_groups: Vec::new(),
            sensors_cached_snap_timestamp: None,
            sensors_cached_search: String::new(),
            sensors_cached_sort: String::new(),
            sensors_cached_sort_desc: false,
            sudo_popup: SudoPopupState::default(),
            local_sudo_password: SudoCache::default(),
            import_status_msg: config_load_error.map(|error| {
                (format!("{error}. Restore the settings file and restart before saving."), true, Instant::now())
            }).or(credential_warning),
            notified_ssh_error: None,
            settings_modal_open: false,
            backup_ui: settings::BackupUiState::default(),
            logs_window: Default::default(),
            log_settings: config_file.logs,

            proc_properties_modal_open: false,
            proc_properties_pid: 0,
            proc_properties_name: String::new(),
            proc_properties_data: None,
            proc_properties_error: None,
            proc_properties_loading: false,
            proc_details_receiver: Arc::new(Mutex::new(None)),

            proc_maps_modal_open: false,
            proc_maps_pid: 0,
            proc_maps_name: String::new(),
            proc_maps_data: None,
            proc_maps_error: None,
            proc_maps_search: String::new(),
            proc_maps_loading: false,
            proc_maps_receiver: Arc::new(Mutex::new(None)),

            proc_open_files_modal_open: false,
            proc_open_files_pid: 0,
            proc_open_files_name: String::new(),
            proc_open_files_data: None,
            proc_open_files_error: None,
            proc_open_files_search: String::new(),
            proc_open_files_loading: false,
            proc_open_files_receiver: Arc::new(Mutex::new(None)),

            proc_affinity_modal_open: false,
            proc_affinity_pid: 0,
            proc_affinity_start_marker: None,
            proc_affinity_name: String::new(),
            proc_affinity_host_id: None,
            proc_affinity_cores: Vec::new(),
            proc_affinity_total_cores: 0,
            proc_affinity_error: None,
            proc_affinity_loading: false,
            proc_affinity_receiver: Arc::new(Mutex::new(None)),

            docker_page: crate::docker::page::DockerPage::with_sudo_hosts(config_file.docker_sudo_hosts.clone()),
            dockerize_review: None,
            ssh_dockerize_projects: HashMap::new(),
            apps_manager,
            remote_apps_managers,

            // ADB / Android Device Cockpit State
            adb_devices,
            adb_tauri_opened: HashSet::new(),
            add_device_selector_modal_open: false,
            adb_add_modal_open: false,
            adb_detected_devices: Vec::new(),
            adb_wireless_ip_input: String::new(),
            adb_wireless_port_input: "5555".to_string(),
            adb_device_name_input: String::new(),
            adb_active_subtab: AdbSubTab::Overview,
            adb_telemetry_cache: HashMap::new(),
            adb_telemetry_pending: HashSet::new(),
            adb_telemetry_results: Arc::new(Mutex::new(HashMap::new())),
            adb_data_serial: String::new(),
            adb_queries_loaded: HashSet::new(),
            adb_status_msg: None,
            adb_input_text_field: String::new(),
            adb_clipboard_cache: HashMap::new(),
            adb_clipboard_send_text: String::new(),
            adb_shell_cmd_input: String::new(),
            adb_shell_history: Vec::new(),
            adb_file_current_path: "/sdcard".to_string(),
            adb_file_entries: Vec::new(),
            adb_fastboot_partition: "boot".to_string(),
            adb_package_filter: String::new(),
            adb_package_is_system: false,
            adb_packages_cache: Vec::new(),
            adb_scrcpy_max_fps: 60,
            adb_scrcpy_bitrate_mbps: 8,
            adb_scrcpy_stay_awake: true,
            adb_scrcpy_screen_off: false,
            adb_scrcpy_no_audio: false,
            adb_scrcpy_children: HashMap::new(),
            adb_mirror_mode: AdbScreenMirrorMode::BuiltIn,
            adb_mirror_active: false,
            adb_mirror_texture: None,
            adb_mirror_frame_rx: None,
            adb_mirror_stop_tx: None,
            adb_mirror_last_frame_time: None,
            adb_mirror_fps: 0.0,
            adb_mirror_device_res: (800, 1280),
            adb_mirror_drag_start: None,
            adb_screenshare_text_input: String::new(),
            adb_file_filter: String::new(),

            // Phone Link Suite State Defaults
            adb_notifications: Vec::new(),
            adb_call_logs: Vec::new(),
            adb_dialer_input: String::new(),
            adb_sms_messages: Vec::new(),
            adb_sms_selected_contact: None,
            adb_sms_input: String::new(),
            adb_photos: Vec::new(),
            adb_selected_photo: None,
            adb_photo_preview: None,
            adb_dnd_enabled: false,
            adb_audio_muted: false,
            adb_media_playing: false,
            adb_notifications_filter: String::new(),
            adb_call_search: String::new(),
            adb_sms_search: String::new(),
            adb_quick_call_number: String::new(),
            #[cfg(target_os = "linux")]
            settings_storage,
        };
        if migrate_credentials {
            app.persist_config();
        }
        app
    }
}
