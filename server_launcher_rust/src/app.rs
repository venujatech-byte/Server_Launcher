#[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
pub(crate) mod protected_startup_lab;
#[cfg(target_os = "linux")]
pub(crate) use storage_backup::restore_panel as protected_restore;
use crate::theme::CompactTooltip;
mod workspace;
#[path = "../../shared/app/servers.rs"]
mod servers;
mod listeners;
#[cfg(all(target_os = "linux", not(all(feature = "protected-startup-lab", debug_assertions))))]
pub(crate) mod protected_entry;
#[path = "../../shared/app/server_detail.rs"]
mod server_detail;
#[path = "../../shared/app/scripts.rs"]
mod scripts;
#[path = "../../shared/app/commands.rs"]
mod commands;
mod systemd;
#[cfg(target_os = "linux")]
mod cold_close;
#[cfg(target_os = "linux")]
#[cfg_attr(all(feature = "protected-startup-lab", debug_assertions), allow(dead_code))]
pub(crate) mod first_protection;
#[cfg(target_os = "linux")]
#[path = "../../shared/ui_kit/secret_field.rs"]
mod vault_input;
#[cfg(target_os = "linux")]
mod saved_password_reveal;
mod settings;
#[cfg(debug_assertions)]
#[path = "../../shared/frame_trace.rs"]
mod frame_trace;
mod ssh;
pub(crate) use ssh::{DesktopDirectoryPicker, DesktopTransfer};
mod sensors;

use crate::config::{ConfigFile, CustomScript, SavedCommand, SshRemoteHost};
use crate::modals::{
    render_add_edit_modal, render_command_modal, render_command_palette,
    render_close_confirmation_modal, render_new_service_modal, render_script_modal,
    render_ssh_host_modal, render_remote_start_server_modal, render_remote_reboot_modal, render_remote_shutdown_modal, render_sudo_modal, AddEditModalState, CloseConfirmChoice,
    CommandPaletteState, ModalAction, NewServiceModalState, PaletteAction,
    RemoteRebootModalState, RemoteShutdownModalState, RemoteStartServerModalState, SshHostModalState, SudoModalState,
};
use crate::scripts::{
    check_local_sudo_needs_password, execute_local_script, execute_remote_script,
    script_requires_sudo, ScriptExecution, ScriptModalState, ScriptRunStatus,
};
use crate::commands::{CommandModalState, TerminalCommandStatus, TerminalSession};
use crate::systemd::{
    control_local_service, control_remote_service, create_local_service, create_remote_service,
    delete_local_drop_in, fetch_local_journal, fetch_remote_journal, list_local_services,
    list_remote_services, write_local_unit_file, SystemdService,
};
use crate::remote::{
    build_remote_restart_cmd, build_remote_start_cmd,
    build_ssh_command,
    fetch_remote_listeners, guess_remote_start_cmd,
    import_from_ssh_config, launch_external_ssh_terminal, test_ssh_connection,
    RemoteListener, RemoteStoppedServer,
};
use crate::scanner::{get_lan_ip, SystemPortScanner};
use crate::service::{LogKind, Service, ServiceState};
use crate::theme::ThemeMode;
use eframe::egui;
use egui::{
    Color32, Context, Frame, Key, Modifiers, RichText, Rounding, ScrollArea, Stroke, Ui,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::System;

const MACHINE_RAIL_WIDTH: f32 = 52.0;
const WORKSPACE_SIDEBAR_WIDTH: f32 = 380.0;
const SERVERS_SIDEBAR_WIDTH: f32 = 318.0;
const SENSORS_SIDEBAR_WIDTH: f32 = 240.0;
const WORKSPACE_GAP: f32 = 8.0;
const WORKSPACE_HEADER_HEIGHT: f32 = 38.0;
const WORKSPACE_SIDEBAR_MARGIN: egui::Margin = egui::Margin {
    left: 14.0, right: 12.0, top: 0.0, bottom: 0.0,
};

#[derive(Clone, Debug)]
pub enum SlashAction {
    Start,
    Stop,
    Restart,
    Clear,
    Status,
    Edit,
    Help,
    Console,
    SendStdin(String),
    RunAction(String),
    OpenLink(String),
}

#[derive(Clone, Debug)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    pub category: &'static str,
    pub action: SlashAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Servers,
    Scripts,
    Commands,
    SystemMD,
    Sensors,
    Files,
    Apps,
    Docker,
}

impl SidebarTab {
    pub fn label(&self) -> &'static str {
        match self {
            SidebarTab::Servers => "\u{e153} Servers",
            SidebarTab::Scripts => "\u{e2ed} Scripts",
            SidebarTab::Commands => "\u{e181} Cmds",
            SidebarTab::SystemMD => "\u{e245} SystemD",
            SidebarTab::Files => "Files",
            SidebarTab::Apps => "Apps",
            SidebarTab::Docker => "Docker",
            SidebarTab::Sensors => "\u{e186} Sensors",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemdTab {
    Status,
    Files,
    Dependencies,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensorsSubTab {
    Overview,
    TopApps,
    Cpu,
    Ram,
    Gpu,
    Storage,
    Wifi,
    DataUsage,
    Power,
    Bluetooth,
    Temperature,
}

/// A service operation retained for an authenticated retry on its original host.
#[derive(Clone, Debug)]
pub enum PendingSudoAction {
    UnlockSensorAccess,
    SetChargeLimit { battery: String, limit: u32 },
    ServiceAction { unit: String, action: &'static str, user_mode: bool },
    CreateService { def: crate::systemd::NewServiceDefinition },
    SaveUnitFile { path: String, content: String, user_mode: bool },
    CreateDropIn { path: String, content: String, user_mode: bool },
    DeleteDropIn { path: String, user_mode: bool },
    ReadUnitFile { path: String, user_mode: bool },
    ReadJournal { unit: String, user_mode: bool },
    QueryEnabled { unit: String, user_mode: bool },
    InspectUnit { unit: String, user_mode: bool },
}

impl PendingSudoAction {
    fn restarts_docker(&self) -> bool {
        matches!(self, Self::ServiceAction {
            unit, action: "restart", user_mode: false
        } if unit == "docker.service")
    }

    // A file may already be written when reload asks for sudo. Resume without recreating it.
    fn authenticated_retry(self, error: &str) -> Self {
        match &self {
            Self::CreateService { def } if error.starts_with("Unit file created,") || error.starts_with("Unit file saved,") || error.starts_with("File saved,") => {
                if let Ok(unit) = crate::systemd::service_unit_name(def) {
                    return Self::ServiceAction { unit, action: "finish-create", user_mode: def.is_user };
                }
            }
            Self::CreateDropIn { path, content, user_mode } if error.starts_with("Drop-in created,") || error.starts_with("File saved,") => {
                return Self::SaveUnitFile { path: path.clone(), content: content.clone(), user_mode: *user_mode };
            }
            _ => {}
        }
        self
    }

    fn key(&self, host_id: Option<&str>) -> String {
        let (kind, target, user_mode) = match self {
            Self::UnlockSensorAccess => ("hardware", "local", false),
            Self::SetChargeLimit { battery, .. } => ("charge-limit", battery.as_str(), false),
            Self::ServiceAction { unit, user_mode, .. } => ("control", unit.as_str(), *user_mode),
            Self::CreateService { def } => ("create", def.name.as_str(), def.is_user),
            Self::SaveUnitFile { path, user_mode, .. } => ("save", path.as_str(), *user_mode),
            Self::CreateDropIn { path, user_mode, .. } => ("create-dropin", path.as_str(), *user_mode),
            Self::DeleteDropIn { path, user_mode } => ("delete", path.as_str(), *user_mode),
            Self::ReadUnitFile { path, user_mode } => ("read", path.as_str(), *user_mode),
            Self::ReadJournal { unit, user_mode } => ("journal", unit.as_str(), *user_mode),
            Self::QueryEnabled { unit, user_mode } => ("enabled", unit.as_str(), *user_mode),
            Self::InspectUnit { unit, user_mode } => ("inspect", unit.as_str(), *user_mode),
        };
        format!("{}:{}:{}:{}", host_id.unwrap_or("local"), kind, target, user_mode)
    }
}

enum SystemdActionValue {
    Message(String),
    FileContent(String),
    Journal(String),
    Enabled(bool),
    Status(SystemdService),
}

struct SystemdActionResult {
    docker_restart_started: Option<std::time::SystemTime>,
    key: String,
    action: Option<PendingSudoAction>,
    host_id: Option<String>,
    host_lifetime: Option<Arc<()>>,
    from_popup: bool,
    result: Result<SystemdActionValue, String>,
}

fn remote_host_lifetime_matches(active: &HashMap<String, Arc<()>>, id: &str, lifetime: &Arc<()>) -> bool {
    active.get(id).is_some_and(|current| Arc::ptr_eq(current, lifetime))
}

fn remote_host_cache_key_matches(id: &str, key: &str) -> bool {
    key.split_once(':').is_some_and(|(key_id, _)| key_id == id)
}

#[cfg(test)]
mod remote_host_lifetime_tests {
    use super::*;

    #[test]
    fn late_completion_cannot_publish_after_host_id_reuse() {
        let mut active = HashMap::new();
        let old = Arc::new(());
        active.insert("host".to_owned(), old.clone());
        assert!(remote_host_lifetime_matches(&active, "host", &old));
        active.remove("host");
        let replacement = Arc::new(());
        active.insert("host".to_owned(), replacement.clone());
        assert!(!remote_host_lifetime_matches(&active, "host", &old));
        assert!(remote_host_lifetime_matches(&active, "host", &replacement));
        assert!(remote_host_cache_key_matches("host", "host:unit:system"));
        assert!(!remote_host_cache_key_matches("host", "host2:unit:system"));
    }
}

/// State for the sudo-password popup dialog.
#[path = "../../shared/sudo_cache.rs"]
mod sudo_cache;
use sudo_cache::SudoCache;
use zeroize::Zeroizing;

#[derive(Clone, Debug)]
pub struct SudoPopupState {
    pub open: bool,
    pub pending: Option<PendingSudoAction>,
    pub host_id: Option<String>,
    pub password_input: String,
    pub remember_password: bool,
    pub error: Option<String>,
    pub just_opened: bool,
}

impl Default for SudoPopupState {
    fn default() -> Self {
        Self {
            open: false,
            pending: None,
            host_id: None,
            password_input: String::new(),
            remember_password: true,
            error: None,
            just_opened: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProcessGroupSummary {
    pub key: String,
    pub display_name: String,
    pub sum_cpu: f32,
    pub cpu_usage_available: bool,
    pub sum_mem: u64,
    pub sum_disk_rate: f64,
    pub disk_rate_available: bool,
    pub sum_net_rate: f64,
    pub net_rate_available: bool,
    pub sum_net_bytes: u64,
    pub sum_net_bytes_available: bool,
    pub sum_gpu: f32,
    pub sum_power_watts: f32,
    pub is_app: bool,
    pub pids: Vec<u32>,
    pub children: Vec<crate::sensors::ProcessSensorInfo>,
}

fn filtered_processes<'a>(apps: &'a [crate::sensors::ProcessSensorInfo], query: &str) -> Vec<&'a crate::sensors::ProcessSensorInfo> {
    apps.iter().filter(|app| query.is_empty() || app.name.to_lowercase().contains(query)
        || app.pid.to_string().contains(query) || app.status.to_lowercase().contains(query)).collect()
}

fn selected_process_present(apps: &[crate::sensors::ProcessSensorInfo], pid: u32, start: Option<u64>) -> bool {
    start.is_some() && apps.iter().any(|process| process.pid == pid && process.start_marker == start)
}

#[cfg(test)]
mod process_filter_tests {
    #[test]
    fn selection_requires_same_process_start() {
        let apps = [crate::sensors::ProcessSensorInfo { pid: 42, start_marker: Some(100), ..Default::default() }];
        assert!(super::selected_process_present(&apps, 42, Some(100)));
        assert!(!super::selected_process_present(&apps, 42, Some(99)));
        assert!(!super::selected_process_present(&apps, 42, None));
    }

    #[test]
    fn search_includes_processes_beyond_the_old_limit() {
        let apps: Vec<_> = (1..=300).map(|pid| crate::sensors::ProcessSensorInfo { pid, name: format!("process-{pid}"), ..Default::default() }).collect();
        let found = super::filtered_processes(&apps, "process-300");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, 300);
        assert_eq!(super::filtered_processes(&apps, "").len(), 300);
    }
}

pub use settings::SettingsTab;

const REMOTE_LISTENER_REFRESH: &str = "remote_listener_action_refresh";

#[derive(Clone, Default)]
struct RemoteListenerSnapshot {
    rows: Arc<Vec<RemoteListener>>,
    error: Option<Arc<str>>,
}

#[derive(Default)]
struct RemoteCommandActivity {
    count: usize,
    cancel_generation: u64,
    inactive_since: Option<Instant>,
    timeout: Option<std::time::Duration>,
}

#[allow(dead_code)]
pub struct LauncherApp {
    pub active_sidebar_tab: SidebarTab,
    sidebar_tab_machine: String,
    machine_sidebar_tabs: HashMap<String, SidebarTab>,
    pub scripts: Vec<CustomScript>,
    pub saved_commands: Vec<SavedCommand>,
    command_catalog_view: Option<commands::CommandCatalogView>,
    config_path: PathBuf,
    config_load_error: Option<String>,
    config_extra: crate::config::ExtraFields,
    services: Vec<Service>,
    active_tab: String, // "overview" or service.key
    server_tab_order: Vec<String>,
    active_group_filter: String, // "All" or group name
    lan_ip: String,

    // System monitor and network listener scanner
    sys: System,
    scanner: SystemPortScanner,
    last_poll: Instant,

    // Modals
    add_edit_modal: AddEditModalState,
    palette_modal: CommandPaletteState,

    // Log search state per service key
    search_queries: HashMap<String, String>,
    search_open: HashMap<String, bool>,
    filter_lines: HashMap<String, bool>,

    // Command input state per service key
    input_texts: HashMap<String, String>,
    #[allow(dead_code)]
    input_histories: HashMap<String, Vec<String>>,
    #[allow(dead_code)]
    history_indices: HashMap<String, usize>,

    // Saved stopped external listeners (port -> (name, command, cwd))
    stopped_external: HashMap<u16, (String, String, String)>,

    // Search query specifically for the Server Overview tab
    overview_search_query: String,
    focus_overview_search: bool,

    // Autocomplete navigation state
    autocomplete_selected: usize,

    // Expanded view state for external listening processes
    expanded_listeners: BTreeSet<u16>,

    // Only cards explicitly expanded by the user are kept open.
    pub expanded_server_cards: BTreeSet<String>,

    // External listeners resource monitoring toggle (CPU & RAM)
    show_other_process_metrics: bool,
    other_metrics: HashMap<u32, (f32, f32)>,
    last_other_poll: Instant,

    // Inline terminal state for PC listening processes
    open_inline_terminals: BTreeSet<u16>,
    inline_terminal_sessions: HashMap<u16, ExternalTerminalSession>,
    inline_terminal_inputs: HashMap<u16, String>,

    // Navigation & Remote SSH machines
    selected_machine: String, // "local" or host.id
    ssh_hosts: Vec<SshRemoteHost>,
    remote_host_lifetimes: Arc<Mutex<HashMap<String, Arc<()>>>>,
    saved_host_credential_refs: BTreeSet<String>,
    ssh_host_modal: SshHostModalState,
    #[cfg(target_os = "linux")]
    saved_password_reveal: saved_password_reveal::State,
    desktop_sessions: crate::remote_desktop::session::Sessions,
    #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
    lab_rdp_trust: Option<storage_backup::cold_startup::LabRdpTrust>,
    remote_listeners: Arc<Mutex<HashMap<String, RemoteListenerSnapshot>>>,
    remote_scanning: Arc<Mutex<HashMap<String, Option<(Instant, u32)>>>>,
    remote_terminal_logs: Arc<Mutex<HashMap<String, Arc<Mutex<VecDeque<crate::service::LogEntry>>>>>>,
    remote_command_activity: Arc<Mutex<HashMap<String, RemoteCommandActivity>>>,
    ssh_idle: crate::config::SshIdleSettings,
    ssh_probe_timeouts: crate::config::SshProbeTimeouts,
    remote_desktop_settings: crate::config::RemoteDesktopSettings,
    remote_terminal_inputs: HashMap<String, String>,
    remote_connection_status: Arc<Mutex<HashMap<String, Result<String, String>>>>,
    remote_connecting: Arc<Mutex<BTreeSet<String>>>,
    pub remote_stopped_servers: Arc<Mutex<HashMap<String, Vec<RemoteStoppedServer>>>>,
    pub remote_start_server_modal: RemoteStartServerModalState,
    pub remote_reboot_modal: RemoteRebootModalState,
    pub remote_shutdown_modal: RemoteShutdownModalState,
    pub theme: ThemeMode,
    pub custom_accent_color: Option<String>,
    pub settings_active_tab: SettingsTab,
    pub settings_custom_hex_input: String,
    pub last_applied_palette: Option<crate::theme::ThemePalette>,
    pub app_autostart: bool,
    pub auto_scroll: HashMap<String, bool>,
    proc_info_cache: HashMap<u32, (Option<String>, Option<String>, Instant)>,
    remote_search_query: HashMap<String, String>,
    // Close confirmation dialog state
    tray: tray::State,
    close_confirm_open: bool,
    close_confirmed: bool,
    close_waiting_for_ssh_commands: bool,
    #[cfg(target_os = "linux")]
    cold_close: cold_close::State,

    // ADB / Android Device Cockpit State
    pub adb_devices: Vec<crate::config::AdbDeviceConfig>,
    pub adb_tauri_opened: HashSet<String>,
    pub add_device_selector_modal_open: bool,
    pub adb_add_modal_open: bool,
    pub adb_detected_devices: Vec<crate::adb::AdbDeviceInfo>,
    pub adb_wireless_ip_input: String,
    pub adb_wireless_port_input: String,
    pub adb_device_name_input: String,
    pub adb_active_subtab: AdbSubTab,
    pub adb_telemetry_cache: HashMap<String, crate::adb::AdbDeviceTelemetry>,
    pub adb_telemetry_pending: HashSet<String>,
    pub adb_telemetry_results: Arc<Mutex<HashMap<String, crate::adb::AdbDeviceTelemetry>>>,
    pub adb_data_serial: String,
    pub adb_queries_loaded: HashSet<String>,
    pub adb_status_msg: Option<(String, bool, Instant)>,
    pub adb_input_text_field: String,
    pub adb_clipboard_cache: HashMap<String, String>,
    pub adb_clipboard_send_text: String,
    pub adb_shell_cmd_input: String,
    pub adb_shell_history: Vec<(String, String, bool)>,
    pub adb_file_current_path: String,
    pub adb_file_entries: Vec<crate::adb::AdbFileEntry>,
    pub adb_fastboot_partition: String,
    pub adb_package_filter: String,
    pub adb_package_is_system: bool,
    pub adb_packages_cache: Vec<crate::adb::AdbPackageInfo>,
    pub adb_scrcpy_max_fps: u32,
    pub adb_scrcpy_bitrate_mbps: u32,
    pub adb_scrcpy_stay_awake: bool,
    pub adb_scrcpy_screen_off: bool,
    pub adb_scrcpy_no_audio: bool,
    pub adb_scrcpy_children: HashMap<String, std::process::Child>,
    pub adb_mirror_mode: AdbScreenMirrorMode,

    // Built-in Screen Mirroring State (Native in-app screen share)
    pub adb_mirror_active: bool,
    pub adb_mirror_texture: Option<egui::TextureHandle>,
    pub adb_mirror_frame_rx: Option<std::sync::mpsc::Receiver<(Vec<u8>, usize, usize)>>,
    pub adb_mirror_stop_tx: Option<std::sync::mpsc::Sender<()>>,
    pub adb_mirror_last_frame_time: Option<Instant>,
    pub adb_mirror_fps: f32,
    pub adb_mirror_device_res: (usize, usize),
    pub adb_mirror_drag_start: Option<egui::Pos2>,
    pub adb_screenshare_text_input: String,
    pub adb_file_filter: String,

    // Phone Link Suite State
    pub adb_notifications: Vec<crate::adb::AdbNotification>,
    pub adb_call_logs: Vec<crate::adb::AdbCallLogEntry>,
    pub adb_dialer_input: String,
    pub adb_sms_messages: Vec<crate::adb::AdbSmsMessage>,
    pub adb_sms_selected_contact: Option<String>,
    pub adb_sms_input: String,
    pub adb_photos: Vec<crate::adb::AdbPhotoItem>,
    pub adb_selected_photo: Option<crate::adb::AdbPhotoItem>,
    pub adb_photo_preview: Option<(String, Result<egui::TextureHandle, String>)>,
    pub adb_dnd_enabled: bool,
    pub adb_audio_muted: bool,
    pub adb_media_playing: bool,
    pub adb_notifications_filter: String,
    pub adb_call_search: String,
    pub adb_sms_search: String,
    pub adb_quick_call_number: String,

    // Scripts State
    pub script_executions: HashMap<String, ScriptExecution>,
    pub script_modal: ScriptModalState,
    pub sudo_modal: SudoModalState,
    pub selected_script_id: Option<String>,
    pub script_search_query: String,

    // Commands State
    pub command_modal: CommandModalState,
    pub local_terminal: TerminalSession,
    pub remote_terminals: HashMap<String, TerminalSession>,
    pub saved_command_search: String,
    pub saved_command_category: String,
    pub saved_command_status_msg: Option<(String, bool, Instant)>,

    // SystemMD State
    pub systemd_modal: NewServiceModalState,
    pub local_services: Vec<SystemdService>,
    pub local_services_user: bool,
    pub local_services_loaded: bool,
    pub local_services_cache: Arc<Mutex<HashMap<bool, Vec<SystemdService>>>>,
    pub local_services_in_flight: Arc<Mutex<HashSet<bool>>>,
    pub remote_services: Arc<Mutex<HashMap<String, Vec<SystemdService>>>>,
    pub remote_services_in_flight: Arc<Mutex<HashSet<String>>>,
    pub remote_services_errors: Arc<Mutex<HashMap<String, String>>>,
    pub remote_services_user: HashMap<String, bool>,
    pub selected_service: Option<String>,
    systemd_selection_host: String,
    systemd_host_selections: HashMap<String, String>,
    pub local_journal_logs: Arc<Mutex<HashMap<String, String>>>,
    pub remote_journal_logs: Arc<Mutex<HashMap<String, String>>>,
    pub systemd_actions_in_flight: Arc<Mutex<HashSet<String>>>,
    systemd_action_results: Arc<Mutex<VecDeque<SystemdActionResult>>>,
    remote_sudo_passwords: HashMap<String, SudoCache>,
    service_details_cache: HashMap<String, (SystemdService, Instant)>,
    service_query_errors: HashMap<String, Instant>,
    pub remote_service_action_msg: Arc<Mutex<Option<String>>>,
    pub service_search_query: String,
    pub service_action_msg: Option<String>,
    pub service_enabled_cache: HashMap<String, (bool, Instant)>,
    pub journal_refresh_interval: u32,
    pub last_journal_refresh: Instant,

    // SystemMD Tabs & Files / Dependencies state:
    pub systemd_tab: SystemdTab,
    pub systemd_files_cache: Arc<Mutex<HashMap<String, (crate::systemd::UnitFilesInfo, Instant)>>>,
    pub systemd_files_in_flight: Arc<Mutex<HashSet<String>>>,
    pub systemd_file_content_cache: Arc<Mutex<HashMap<String, Result<String, String>>>>,
    pub systemd_selected_file: Option<String>,
    pub systemd_file_content: String,
    pub systemd_file_original: String,
    systemd_editor_context: Option<(String, bool)>,
    pub systemd_file_status_msg: Option<(String, bool)>,
    pub systemd_new_dropin_open: bool,
    pub systemd_new_dropin_name: String,
    pub systemd_new_dropin_template: usize,
    systemd_new_dropin_content: String,
    pub systemd_deps_cache: Arc<Mutex<HashMap<String, (crate::systemd::UnitDependenciesInfo, Instant)>>>,
    pub systemd_deps_in_flight: Arc<Mutex<HashSet<String>>>,
    pub systemd_deps_history: Vec<String>,
    pub systemd_deps_filter: String,
    pub systemd_deps_view_mode: usize,

    // Sensors State (Asynchronous background polling for zero UI lag)
    pub sensors_collector: Arc<Mutex<crate::sensors::SystemSensorsCollector>>,
    pub sensors_in_flight: Arc<std::sync::atomic::AtomicBool>,
    pub sensors_shared_snapshot: Arc<Mutex<Arc<crate::sensors::SystemSensorsSnapshot>>>,
    pub sensors_snapshot: Arc<crate::sensors::SystemSensorsSnapshot>,
    pub sensors_refresh_interval: u32,
    sensors_permission_answered: bool,
    sensors_permission_error: Option<String>,
    sensors_refresh_after_grant: bool,
    pub last_sensors_refresh: Instant,
    pub remote_sensors_snapshots: Arc<Mutex<HashMap<String, Arc<crate::sensors::SystemSensorsSnapshot>>>>,
    pub remote_sensors_in_flight: Arc<Mutex<HashSet<String>>>,
    pub remote_sensors_last_fetch: Arc<Mutex<HashMap<String, Instant>>>,
    pub remote_sensors_errors: Arc<Mutex<HashMap<String, String>>>,
    pub remote_bluetooth_snapshots: Arc<Mutex<HashMap<String, crate::bluetooth::BluetoothSnapshot>>>,
    pub remote_bluetooth_in_flight: Arc<Mutex<HashSet<String>>>,
    pub remote_bluetooth_last_fetch: Arc<Mutex<HashMap<String, Instant>>>,
    #[allow(dead_code)]
    pub sensors_search_query: String,
    #[allow(dead_code)]
    pub sensors_category_filter: String,
    pub sensors_top_apps_sort: String,
    pub sensors_top_apps_sort_desc: bool,
    #[allow(dead_code)]
    pub sensors_top_apps_group_by_app: bool,
    pub sensors_top_apps_expanded_groups: HashSet<String>,
    pub sensors_top_apps_selected_pid: Option<u32>,
    pub sensors_top_apps_selected_start: Option<u64>,
    #[allow(dead_code)]
    pub sensors_top_apps_normalize_cpu: bool,
    pub sensors_top_apps_status_msg: Option<(String, bool, Instant)>,
    pub remote_process_results: Arc<Mutex<VecDeque<(String, bool)>>>,
    pub sensors_subtab: SensorsSubTab,
    pub sensors_top_apps_visited: bool,
    pub sensors_top_apps_section_apps_expanded: bool,
    pub sensors_top_apps_section_bg_expanded: bool,
    pub current_sensors_host: Option<String>,
    pub cpu_history: VecDeque<f32>,
    pub cpu_core_histories: Vec<VecDeque<f32>>,
    pub cpu_peak_usage: f32,
    pub ram_history: VecDeque<(f32, f32)>,
    pub disk_write_history: VecDeque<f32>,
    pub disk_read_history: VecDeque<f32>,
    pub net_tx_history: VecDeque<f32>,
    pub net_rx_history: VecDeque<f32>,
    pub net_peak_mb: f32,
    pub gpu_mode: usize,
    pub selected_gpu_idx: usize,
    pub selected_disk_idx: usize,
    pub per_disk_write_history: std::collections::HashMap<String, VecDeque<f32>>,
    pub per_disk_read_history: std::collections::HashMap<String, VecDeque<f32>>,
    pub last_telemetry_sample: Option<Instant>,

    // Power & Battery State (matching Image 1)
    pub power_ceiling: f32,
    pub cpu_tdp_profile: crate::power::CpuTdpProfile,

    // Bluetooth Control State (matching Image 3)
    pub bt_radio_on: bool,
    pub bt_discoverable: bool,
    pub bluetooth_snapshot: Arc<Mutex<crate::bluetooth::BluetoothSnapshot>>,
    pub bluetooth_in_flight: Arc<std::sync::atomic::AtomicBool>,
    pub bluetooth_scanning: Arc<std::sync::atomic::AtomicBool>,
    pub bluetooth_last_query: Instant,

    // Wi-Fi Control State (matching Image 4)
    pub wifi_snapshot: Arc<Mutex<crate::wifi::WifiSnapshot>>,
    pub wifi_selected_interface: Option<String>,
    pub wifi_in_flight: Arc<std::sync::atomic::AtomicBool>,
    pub wifi_last_query: Instant,
    pub wifi_status_msg: Option<(String, bool, Instant)>,
    pub wifi_action_in_flight: Arc<std::sync::atomic::AtomicBool>,
    pub wifi_action_results: Arc<Mutex<VecDeque<(String, bool, bool)>>>,
    // Power Subsystem Status Toast
    pub power_status_msg: Option<(String, bool, Instant)>,

    // Cached grouped processes for Top Apps tab (prevents re-filtering and sorting every frame)
    pub sensors_cached_apps_groups: Vec<ProcessGroupSummary>,
    pub sensors_cached_bg_groups: Vec<ProcessGroupSummary>,
    pub sensors_cached_snap_timestamp: Option<Instant>,
    pub sensors_cached_search: String,
    pub sensors_cached_sort: String,
    pub sensors_cached_sort_desc: bool,

    // Sudo popup for local system-level systemd operations
    pub sudo_popup: SudoPopupState,
    pub(crate) local_sudo_password: SudoCache,

    // Import status notification: (message, is_error, timestamp)
    pub import_status_msg: Option<(String, bool, Instant)>,
    notified_ssh_error: Option<(String, String)>,

    // Settings window open state
    pub settings_modal_open: bool,
    backup_ui: settings::BackupUiState,
    logs_window: crate::launcher_logs_view::LogsWindow,
    log_settings: crate::launcher_logs::LogSettings,

    // Process Diagnostics & Control Modals (Properties, Memory Maps, Open Files, Set Affinity)
    pub proc_properties_modal_open: bool,
    pub proc_properties_pid: u32,
    pub proc_properties_name: String,
    pub proc_properties_data: Option<crate::procmgr::ProcessDetails>,
    pub proc_properties_error: Option<String>,
    pub proc_properties_loading: bool,
    pub proc_details_receiver: Arc<Mutex<Option<(u32, Result<crate::procmgr::ProcessDetails, String>)>>>,

    pub proc_maps_modal_open: bool,
    pub proc_maps_pid: u32,
    pub proc_maps_name: String,
    pub proc_maps_data: Option<Vec<crate::procmgr::MemoryMapEntry>>,
    pub proc_maps_error: Option<String>,
    pub proc_maps_search: String,
    pub proc_maps_loading: bool,
    pub proc_maps_receiver: Arc<Mutex<Option<(u32, Result<Vec<crate::procmgr::MemoryMapEntry>, String>)>>>,

    pub proc_open_files_modal_open: bool,
    pub proc_open_files_pid: u32,
    pub proc_open_files_name: String,
    pub proc_open_files_data: Option<Vec<crate::procmgr::OpenFileEntry>>,
    pub proc_open_files_error: Option<String>,
    pub proc_open_files_search: String,
    pub proc_open_files_loading: bool,
    pub proc_open_files_receiver: Arc<Mutex<Option<(u32, Result<Vec<crate::procmgr::OpenFileEntry>, String>)>>>,

    pub proc_affinity_modal_open: bool,
    pub proc_affinity_pid: u32,
    pub proc_affinity_start_marker: Option<u64>,
    pub proc_affinity_name: String,
    pub proc_affinity_host_id: Option<String>,
    pub proc_affinity_cores: Vec<bool>,
    pub proc_affinity_total_cores: usize,
    pub proc_affinity_error: Option<String>,
    pub proc_affinity_loading: bool,
    pub proc_affinity_receiver: Arc<Mutex<Option<(u32, Result<Vec<usize>, String>)>>>,

    docker_page: crate::docker::page::DockerPage,
    dockerize_review: Option<crate::docker::dockerize_review::ProjectReview>,
    ssh_dockerize_projects: HashMap<(String, u16), crate::docker::dockerize_review::SshProject>,

    // Local Host Apps Manager State
    pub apps_manager: crate::apps::AppsManagerState,
    remote_apps_managers: std::collections::HashMap<String, crate::apps::AppsManagerState>,
    // Keep the Linux storage lease through destruction of the other fields.
    #[cfg(target_os = "linux")]
    settings_storage: AppSettingsStorage,
}

pub struct ExternalTerminalSession {
    pub logs: Arc<Mutex<VecDeque<crate::service::LogEntry>>>,
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum WindowButtonKind {
    Minimize,
    Maximize(bool),
    Close,
}

pub(crate) fn render_titlebar(ctx: &Context, title: &str, p: &crate::theme::ThemePalette) -> bool {
    let mut closed = false;
    egui::TopBottomPanel::top("custom_titlebar")
        .show_separator_line(false)
        .exact_height(24.0)
        .frame(
            Frame::none()
                .fill(p.bg_header)
                .inner_margin(egui::Margin {
                    left: 10.0,
                    right: 0.0,
                    top: 0.0,
                    bottom: 0.0,
                }),
        )
        .show(ctx, |ui| {
            let maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);

            // Entire titlebar area is draggable to move window; double-click toggles maximize
            let titlebar_drag = ui.interact(
                ui.max_rect(),
                ui.id().with("custom_titlebar_drag"),
                egui::Sense::click_and_drag(),
            );
            if titlebar_drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if titlebar_drag.double_clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                // Right window controls: only Minimize, Maximize, and Close
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;

                    // 1. Close (far right)
                    if render_window_button(ui, WindowButtonKind::Close, p) {
                        closed = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }

                    // 2. Maximize / Restore (middle)
                    if render_window_button(ui, WindowButtonKind::Maximize(maximized), p) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }

                    // 3. Minimize (left)
                    if render_window_button(ui, WindowButtonKind::Minimize, p) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    if !title.is_empty() {
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            render_app_logo(ui, 18.0);
                            ui.add_space(6.0);
                            ui.add(egui::Label::new(RichText::new(title).size(11.5).color(p.text_muted)).truncate())
                                .hover_tip(title);
                        });
                    }
                });
            });
        });
    closed
}

fn launcher_titlebar(ctx: &Context, p: &crate::theme::ThemePalette, caption: &str) -> bool {
    render_titlebar(ctx, caption, p)
}

fn render_window_button(
    ui: &mut egui::Ui,
    kind: WindowButtonKind,
    palette: &crate::theme::ThemePalette,
) -> bool {
    let size = egui::vec2(34.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = resp.hovered();

    let (bg_color, stroke_color) = match kind {
        WindowButtonKind::Close => {
            if hovered {
                (Color32::from_rgb(232, 17, 35), Color32::WHITE)
            } else {
                (Color32::TRANSPARENT, palette.text_secondary)
            }
        }
        _ => {
            if hovered {
                (
                    if palette.is_dark {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 22)
                    } else {
                        Color32::from_rgba_unmultiplied(0, 0, 0, 18)
                    },
                    palette.text_primary,
                )
            } else {
                (Color32::TRANSPARENT, palette.text_secondary)
            }
        }
    };

    if bg_color != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::ZERO, bg_color);
    }

    let painter = ui.painter();
    let center = rect.center();
    let stroke = Stroke::new(1.0_f32, stroke_color);

    match kind {
        WindowButtonKind::Minimize => {
            let y = center.y + 1.0;
            painter.line_segment(
                [egui::pos2(center.x - 4.0, y), egui::pos2(center.x + 4.0, y)],
                stroke,
            );
        }
        WindowButtonKind::Maximize(maximized) => {
            if maximized {
                // Restore icon: two overlapping squares
                let back_top_left = egui::pos2(center.x - 2.5, center.y - 3.5);
                let back_top_right = egui::pos2(center.x + 3.5, center.y - 3.5);
                let back_bottom_right = egui::pos2(center.x + 3.5, center.y + 2.5);
                painter.line_segment([back_top_left, back_top_right], stroke);
                painter.line_segment([back_top_right, back_bottom_right], stroke);

                let front_rect = egui::Rect::from_min_size(
                    egui::pos2(center.x - 3.5, center.y - 2.5),
                    egui::vec2(6.0, 6.0),
                );
                painter.rect_stroke(front_rect, Rounding::ZERO, stroke);
            } else {
                // Maximize icon: crisp square outline
                let square = egui::Rect::from_center_size(center, egui::vec2(8.0, 8.0));
                painter.rect_stroke(square, Rounding::ZERO, stroke);
            }
        }
        WindowButtonKind::Close => {
            let d = 3.5;
            painter.line_segment(
                [egui::pos2(center.x - d, center.y - d), egui::pos2(center.x + d, center.y + d)],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(center.x + d, center.y - d), egui::pos2(center.x - d, center.y + d)],
                stroke,
            );
        }
    }

    resp.hover_tip(match kind {
        WindowButtonKind::Minimize => "Minimize",
        WindowButtonKind::Maximize(true) => "Restore",
        WindowButtonKind::Maximize(false) => "Maximize",
        WindowButtonKind::Close => "Close",
    })
    .clicked()
}

fn ssh_identity_link(ui: &mut Ui, text: RichText, full_text: &str, hover_fill: Color32) -> bool {
    let background = ui.painter().add(egui::Shape::Noop);
    let response = ui.add(egui::Label::new(text).truncate().sense(egui::Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter().set(background, egui::Shape::rect_filled(
            response.rect.expand2(egui::vec2(3.0, 1.0)), Rounding::same(4.0), hover_fill,
        ));
    }
    response.on_hover_ui(|ui| {
        ui.label(RichText::new("Edit SSH host").size(11.0).strong());
        ui.label(RichText::new(full_text).size(10.5).weak());
    }).clicked()
}

impl LauncherApp {
    fn workspace_sidebar_width(&self) -> f32 {
        match self.active_sidebar_tab {
            SidebarTab::Servers => SERVERS_SIDEBAR_WIDTH,
            SidebarTab::Sensors => SENSORS_SIDEBAR_WIDTH,
            _ => WORKSPACE_SIDEBAR_WIDTH,
        }
    }

    }

include!("app/startup.rs");
include!("../../shared/app/sensors/refresh_jobs.rs");
include!("../../shared/app/services/lifecycle.rs");
include!("../../shared/app/services/inline_terminal.rs");
include!("app/pages/desktop_session_launch.rs");
include!("../../shared/app/popups/palette_catalog.rs");
include!("app/services/systemd_queries.rs");

include!("../../shared/app/layout/brand_widgets.rs");

fn read_proc_cmd_and_cwd(pid: u32) -> (Option<String>, Option<String>) {
    #[cfg(target_os = "linux")]
    {
        let cmd = std::fs::read(format!("/proc/{}/cmdline", pid)).ok().and_then(|bytes| {
            let args: Vec<String> = bytes
                .split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).to_string())
                .collect();
            if args.is_empty() {
                None
            } else {
                Some(args.join(" "))
            }
        });
        let cwd = std::fs::read_link(format!("/proc/{}/cwd", pid))
            .ok()
            .map(|p| p.to_string_lossy().to_string());
        (cmd, cwd)
    }
    #[cfg(not(target_os = "linux"))]
    {
        (None, None)
    }
}

include!("app/layout/toolbar.rs");
include!("../../shared/app/layout/machine_rail.rs");
include!("../../shared/app/pages/workspace_router.rs");
include!("../../shared/app/popups/server_editor.rs");
include!("../../shared/app/popups/command_palette.rs");
include!("../../shared/app/popups/ssh_host_editor.rs");
include!("../../shared/app/popups/script_editor.rs");
include!("../../shared/app/popups/script_sudo.rs");
include!("../../shared/app/popups/saved_command_editor.rs");
include!("../../shared/app/popups/service_creator.rs");
include!("../../shared/app/popups/remote_server_start.rs");
include!("../../shared/app/popups/remote_reboot.rs");
include!("../../shared/app/popups/remote_shutdown.rs");
include!("../../shared/app/popups/notification.rs");
include!("../../shared/app/pages/local_workspace.rs");
include!("app/pages/ssh_workspace.rs");
#[path = "../../shared/app/tray.rs"]
mod tray;
include!("../../shared/app/popups/close_confirmation.rs");
include!("../../shared/app/layout/process_sampling.rs");
include!("app/runtime.rs");
include!("../../shared/app/popups/process_context_menu.rs");

include!("../../shared/app/sensors/display_formats.rs");

include!("../../shared/app/sensors/charts/line.rs");
include!("../../shared/app/sensors/charts/memory.rs");
include!("../../shared/app/sensors/charts/storage.rs");
include!("../../shared/app/sensors/charts/axes.rs");
include!("../../shared/app/sensors/charts/power.rs");

include!("app/sensors/battery_summary.rs");

include!("../../shared/app/sensors/metric_history.rs");

include!("../../shared/app/sensors/metric_values.rs");

include!("../../shared/app/sensors/card_sparkline.rs");

include!("../../shared/app/layout/panel_sizes.rs");

include!("app/tests/layout.rs");

include!("../../shared/app/sensors/stat_cards.rs");

include!("../../shared/app/layout/notebook_tabs.rs");

include!("../../shared/app/layout/listener_console.rs");

include!("../../shared/app/layout/server_card_controls.rs");

include!("../../shared/app/sensors/network_thermal_charts.rs");

impl LauncherApp {
    pub fn refresh_server_list(&mut self) {
        self.scanner.trigger_scan();
        crate::service::reconnect_services(&mut self.services);
        for service in &mut self.services {
            service.poll_status(&self.sys);
        }
    }

    fn get_proc_cmd_and_cwd(&mut self, pid: u32) -> (Option<String>, Option<String>) {
        if let Some((cmd, cwd, last_read)) = self.proc_info_cache.get(&pid) {
            if last_read.elapsed() < std::time::Duration::from_secs(5) {
                return (cmd.clone(), cwd.clone());
            }
        }
        let (cmd, cwd) = read_proc_cmd_and_cwd(pid);
        self.proc_info_cache.insert(pid, (cmd.clone(), cwd.clone(), Instant::now()));
        (cmd, cwd)
    }





    #[inline]
    pub fn palette(&self) -> crate::theme::ThemePalette {
        let mut p = self.theme.palette();
        if let Some(ref acc_str) = self.custom_accent_color {
            if acc_str == "system" || acc_str == "gtk4" {
                p.apply_accent(crate::theme::current_gtk4_accent_color());
            } else if let Some(c) = crate::theme::parse_hex_color(acc_str) {
                p.apply_accent(c);
            }
        }
        p
    }

    #[inline]
    pub fn sensors_accent_color(&self, p: &crate::theme::ThemePalette) -> Color32 {
        p.accent
    }

    pub fn host_display_name(&self, host_id: Option<&str>) -> String {
        if let Some(hid) = host_id {
            self.ssh_hosts
                .iter()
                .find(|h| h.id == hid)
                .map(|h| h.name.clone())
                .unwrap_or_else(|| hid.to_string())
        } else {
            "Local Host".to_string()
        }
    }























}

include!("../../shared/app/services/script_execution.rs");
include!("app/services/systemd_actions.rs");

include!("../../shared/app_storage.rs");
include!("adb_view.rs");
