use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

// Unknown fields belong to the record that read them, not to a later disk merge.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExtraFields(std::collections::BTreeMap<String, serde_json::Value>);

impl std::fmt::Debug for ExtraFields {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<opaque settings>")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomAction {
    pub label: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomLink {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub key: String,
    pub name: String,
    #[serde(default = "default_cwd")]
    pub cwd: String,
    pub command: String,
    #[serde(default)]
    pub stop_command: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default = "default_group")]
    pub group: String,
    #[serde(default)]
    pub own_console: bool,
    #[serde(default)]
    pub auto_restart: bool,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub actions: Vec<CustomAction>,
    #[serde(default)]
    pub links: Vec<CustomLink>,
    #[serde(default)]
    pub server_type: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            key: String::new(),
            name: String::new(),
            cwd: default_cwd(),
            command: String::new(),
            stop_command: String::new(),
            port: 0,
            group: default_group(),
            own_console: false,
            auto_restart: false,
            autostart: false,
            env: HashMap::new(),
            actions: Vec::new(),
            links: Vec::new(),
            server_type: None,
            url: None,
            extra: ExtraFields::default(),
            headers: HashMap::new(),
        }
    }
}

fn default_cwd() -> String {
    ".".to_string()
}

fn default_group() -> String {
    "General".to_string()
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshRemoteHost {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    #[serde(default = "default_ssh_user")]
    pub user: String,
    #[serde(default)]
    pub key_path: String,
    #[serde(default, skip_serializing)]
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_ref: Option<String>,
    #[serde(default)]
    pub remote_cwd: String,
    #[serde(default = "ssh_agent_default")]
    pub use_agent: bool,
    #[serde(default)]
    pub strict_host_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rdp: Option<crate::remote_desktop::profile::RdpProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) vnc: Option<crate::remote_desktop::profile::VncProfile>,
}

fn ssh_agent_default() -> bool {
    true
}

fn default_ssh_port() -> u16 {
    22
}

fn default_ssh_user() -> String {
    "ubuntu".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomScript {
    pub id: String,
    pub name: String,
    pub script: String,
    #[serde(default = "default_script_shell")]
    pub shell: String,
    #[serde(default = "default_cwd")]
    pub cwd: String,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub host_id: Option<String>, // None for Local PC, Some(id) for SSH Host
}

fn default_script_shell() -> String {
    "bash".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedCommand {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_command_category")]
    pub category: String,
    #[serde(default)]
    pub host_id: Option<String>, // None for Local PC, Some(id) for SSH Host
    #[serde(default)]
    pub run_in_terminal: bool,
}

fn default_command_category() -> String {
    "General".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdbDeviceConfig {
    pub id: String,
    pub name: String,
    pub serial: String,
    #[serde(default)]
    pub is_wireless: bool,
    #[serde(default)]
    pub ip_port: Option<String>,
    #[serde(default)]
    pub scrcpy_max_fps: Option<u32>,
    #[serde(default)]
    pub scrcpy_bitrate_mbps: Option<u32>,
    #[serde(default)]
    pub scrcpy_stay_awake: bool,
    #[serde(default)]
    pub scrcpy_turn_screen_off: bool,
    #[serde(default)]
    pub scrcpy_no_audio: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshIdleMode {
    #[default]
    PageOrWindowInactive,
    WindowInactive,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshIdleSettings {
    pub mode: SshIdleMode,
    pub minutes: u32,
}

impl Default for SshIdleSettings {
    fn default() -> Self {
        Self { mode: SshIdleMode::default(), minutes: 5 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteRecordingFormat {
    #[default]
    Mp4,
    Webm,
    PngSequence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteDesktopSettings {
    pub default_quality: crate::remote_desktop::profile::Quality,
    pub default_clipboard: crate::remote_desktop::profile::Clipboard,
    pub default_scaling: crate::remote_desktop::profile::Scaling,
    pub default_auto_reconnect: bool,
    pub show_live_fps: bool,
    pub host_key_enabled: bool,
    #[cfg(windows)]
    pub send_windows_system_keys: bool,
    #[cfg(windows)]
    pub windows_capture_release_function_key: u8,
    pub clipboard_images: bool,
    pub clipboard_image_limit_mb: u8,
    pub warn_unencrypted_vnc: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h264_library_path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot_folder: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_folder: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ffmpeg_path: Option<PathBuf>,
    pub recording_fps: u32,
    pub recording_format: RemoteRecordingFormat,
    pub copy_screenshots_to_clipboard: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for RemoteDesktopSettings {
    fn default() -> Self {
        Self {
            default_quality: crate::remote_desktop::profile::Quality::Auto,
            default_clipboard: crate::remote_desktop::profile::Clipboard::Both,
            default_scaling: crate::remote_desktop::profile::Scaling::Fit,
            default_auto_reconnect: true,
            show_live_fps: false,
            host_key_enabled: true,
            #[cfg(windows)]
            send_windows_system_keys: true,
            #[cfg(windows)]
            windows_capture_release_function_key: 12,
            clipboard_images: true,
            clipboard_image_limit_mb: 16,
            warn_unencrypted_vnc: true,
            h264_library_path: None,
            screenshot_folder: None,
            recording_folder: None,
            ffmpeg_path: None,
            recording_fps: 30,
            recording_format: RemoteRecordingFormat::Mp4,
            extra: ExtraFields::default(),
            copy_screenshots_to_clipboard: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshProbeTimeouts {
    pub connection_test_seconds: u32,
    pub port_scan_seconds: u32,
}

impl Default for SshProbeTimeouts {
    fn default() -> Self {
        Self { connection_test_seconds: 10, port_scan_seconds: 20 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageDownload {
    pub package: String,
    pub manager: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ConfigFile {
    pub servers: Vec<ServerConfig>,
    #[serde(default)]
    pub server_tab_order: Vec<String>,
    #[serde(default)]
    pub ssh_hosts: Vec<SshRemoteHost>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub docker_sudo_hosts: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub adb_devices: Vec<AdbDeviceConfig>,
    #[serde(default)]
    pub scripts: Vec<CustomScript>,
    #[serde(default)]
    pub saved_commands: Vec<SavedCommand>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub package_downloads: std::collections::BTreeMap<String, Vec<PackageDownload>>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub accent_color: Option<String>,
    #[serde(default)]
    pub app_autostart: bool,
    #[serde(default)]
    pub journal_refresh_interval: Option<u32>,
    #[serde(default)]
    pub ssh_idle: SshIdleSettings,
    #[serde(default)]
    pub ssh_probe_timeouts: SshProbeTimeouts,
    #[serde(default)]
    pub remote_desktop: RemoteDesktopSettings,
    #[serde(default)]
    pub logs: crate::launcher_logs::LogSettings,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl ConfigFile {
    // Canonical legacy settings do not declare a schema. Do not guess
    // that a versioned file is legacy simply because its fields overlap.
    #[cfg(target_os = "linux")]
    pub(crate) fn declares_unknown_format(&self) -> bool {
        ["format_version", "schema_version", "backup_version"]
            .iter()
            .any(|name| self.extra.0.contains_key(*name))
    }

    pub fn default_path() -> PathBuf {
        #[cfg(any(windows, target_os = "linux"))]
        if let Some(path) = Self::user_config_path() {
            return path;
        }
        Self::legacy_path()
    }

    #[cfg(windows)]
    fn user_config_path() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .map(|path| path.join("AppData").join("Local"))
            })
            .map(|path| path.join("Server Launcher").join("servers.json"))
    }

    #[cfg(target_os = "linux")]
    fn user_config_path() -> Option<PathBuf> {
        launcher_core::vault::profile::linux_config_home(
            std::env::var_os("XDG_CONFIG_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        )
        .map(|path| path.join("server-launcher").join("servers.json"))
    }

    fn legacy_path() -> PathBuf {
        // Preserve the previous working-directory lookup order.
        let local_path = PathBuf::from("servers.json");
        if local_path.exists() {
            return local_path;
        }

        // Try parent directory (e.g. if running inside server_launcher_rust/)
        let parent_path = PathBuf::from("../servers.json");
        if parent_path.exists() {
            return parent_path;
        }

        local_path
    }

    pub fn load_from_file(path: &Path) -> Self {
        Self::try_load_from_file(path).unwrap_or_default()
    }

    pub(crate) fn try_load_from_file(path: &Path) -> Result<Self, String> {
        if let Some(config) = Self::read_legacy_config(path)? {
            return Ok(config);
        }
        // On Linux the per-user file is authoritative. Historical copies
        // can be imported explicitly without silently reviving a deleted profile.
        #[cfg(windows)]
        if Self::user_config_path().as_deref() == Some(path) {
            return Self::try_load_legacy_fallback();
        }
        Ok(Self::default())
    }

    /// The historical fallbacks after an absent selected per-user file,
    /// without attempting that per-user file. A caller that only observed a
    /// missing root must not race its later protected bootstrap by reading it.
    #[cfg(windows)]
    fn try_load_legacy_fallback() -> Result<Self, String> {
        // Read legacy settings until the first save to the per-user location.
        for legacy in [PathBuf::from("servers.json"), PathBuf::from("../servers.json")] {
            if let Some(config) = Self::read_legacy_config(&legacy)? {
                return Ok(config);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(config) = Self::read_legacy_config(&exe.with_file_name("servers.json"))? {
                return Ok(config);
            }
        }
        Ok(Self::default())
    }

    fn read_legacy_config(path: &Path) -> Result<Option<ConfigFile>, String> {
        // Also covers standalone ADB, remote viewer, askpass and historical
        // fallback paths. A protected or ambiguous profile is not "missing".
        #[cfg(target_os = "linux")]
        let Some(_access) = launcher_core::vault::profile::LegacyAccess::reserve(path)
            .map_err(|_| "Cannot safely read legacy settings. Close other launchers and check the protected profile.")?
        else {
            return Ok(None);
        };
        match fs::read_to_string(path) {
            Ok(content) => parse_saved_settings(&content).map(Some)
                .map_err(|error| format!("Invalid settings for {}: {error}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("Could not read {}: {error}", path.display())),
        }
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        Self::try_load_from_file(path)?;
        if self.ssh_hosts.iter().any(|host| !host.password.is_empty()) {
            return Err("Cannot save an unprotected SSH password.".into());
        }
        let content = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Serialization error: {}", e))?;
        use std::io::Write;
        // Resolve an existing symlink before replacing the file it points to.
        let target = if fs::symlink_metadata(path).is_ok() {
            path.canonicalize().map_err(|e| format!("Config path error: {e}"))?
        } else {
            path.to_path_buf()
        };
        let directory = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        #[cfg(not(target_os = "linux"))]
        fs::create_dir_all(directory)
            .map_err(|e| format!("Could not create configuration directory: {e}"))?;
        // Also fence standalone saves. A first save may have created a
        // previously absent parent since the read, so reserve it now.
        #[cfg(target_os = "linux")]
        let _access = launcher_core::vault::profile::LegacyAccess::for_save(path)
            .map_err(|_| "Legacy settings are protected, busy or unavailable.")?;
        #[cfg(target_os = "linux")]
        if target != path && path.canonicalize().ok().as_ref() != Some(&target) {
            return Err("The settings target changed. Reopen the launcher.".into());
        }
        let mut temp = tempfile::NamedTempFile::new_in(directory)
            .map_err(|e| format!("Could not stage configuration: {e}"))?;
        temp.write_all(content.as_bytes()).and_then(|()| temp.as_file().sync_all())
            .map_err(|e| format!("Write error: {e}"))?;
        temp.persist(&target).map_err(|e| format!("Could not replace configuration: {e}"))?;
        Ok(())
    }
}

fn parse_saved_settings(content: &str) -> Result<ConfigFile, serde_json::Error> {
    serde_json::from_str(content).or_else(|original_error| {
        // Read the historical typed server list without the coercions used
        // by the manual importer for external formats.
        if !content.trim_start().starts_with('[') {
            return Err(original_error);
        }
        let config = ConfigFile {
            servers: serde_json::from_str(content)?,
            ..ConfigFile::default()
        };
        match validate_ids(&config) {
            Ok(()) => Ok(config),
            Err(_) => Err(original_error),
        }
    })
}

/// Parse the whole document before callers update a single service or credential.
/// The flag distinguishes complete settings from a server-only legacy import.
pub(crate) fn parse_import(content: &str) -> Result<(ConfigFile, bool), String> {
    use serde_json::Value;
    const INVALID: &str = "Invalid configuration. Check every record and its unique key.";
    fn map_servers(map: &serde_json::Map<String, Value>) -> Result<Vec<ServerConfig>, String> {
        map.iter().map(|(key, value)| {
            if value.get("port").is_some_and(|p| p.as_u64().is_none_or(|n| n > u16::MAX as u64))
                || ["env", "headers"].iter().any(|name| value.get(*name).is_some_and(|v| !v.is_object()))
                || value.get("args").is_some_and(|v| v.as_array().is_none_or(|a| !a.iter().all(Value::is_string))) {
                return Err(INVALID.into());
            }
            parse_server_json_value(key, value).ok_or_else(|| INVALID.into())
        }).collect()
    }
    if content.trim().is_empty() { return Err("File is empty".into()); }
    let mut value: Value = serde_json::from_str(content).map_err(|_| INVALID)?;
    let (mut cfg, full) = if let Some(servers) = value.get_mut("servers") {
        // 1. Try parsing full ConfigFile (when JSON object contains ConfigFile keys).
        if let Some(map) = servers.as_object() {
            *servers = serde_json::to_value(map_servers(map)?).map_err(|_| INVALID)?;
        }
        let full = ["ssh_hosts", "adb_devices", "scripts", "saved_commands", "server_tab_order",
            "theme", "accent_color", "ssh_idle", "ssh_probe_timeouts", "logs", "remote_desktop",
            "app_autostart", "journal_refresh_interval", "package_downloads", "docker_sudo_hosts"]
            .iter().any(|k| value.get(*k).is_some());
        (serde_json::from_value::<ConfigFile>(value).map_err(|_| INVALID)?, full)
    } else {
        let servers = match value {
            // 2. Try parsing as Vec<ServerConfig> array.
            Value::Array(_) => serde_json::from_value(value).map_err(|_| INVALID)?,
            // 3. MCP servers format (Claude Desktop / Gemini CLI / Cursor configs).
            Value::Object(map) if map.contains_key("mcpServers") =>
                map_servers(map.get("mcpServers").and_then(Value::as_object).ok_or(INVALID)?)?,
            // Single server object.
            Value::Object(map) if ["command","url"].iter().any(|k| map.get(*k).is_some_and(Value::is_string)) => {
                let mut single = serde_json::Map::new();
                single.insert("imported".into(), Value::Object(map));
                map_servers(&single)?
            }
            // Dictionary format: { "stitch": { "type": "http", ... } }.
            Value::Object(map) => map_servers(&map)?,
            _ => return Err(INVALID.into()),
        };
        if servers.is_empty() { return Err(INVALID.into()); }
        (ConfigFile { servers, ..Default::default() }, false)
    };
    for server in &mut cfg.servers {
        if server.key.trim().is_empty() { server.key = server.name.to_lowercase().replace(' ', "_"); }
    }
    validate_ids(&cfg)?;
    Ok((cfg, full))
}

pub(crate) fn validate_ids(cfg: &ConfigFile) -> Result<(), String> {
    const INVALID: &str = "Invalid configuration. Check every record and its unique key.";
    fn unique<'a>(mut values: impl Iterator<Item = &'a str>) -> bool {
        let mut seen = std::collections::HashSet::new();
        values.all(|id| !id.trim().is_empty() && seen.insert(id))
    }
    if !unique(cfg.servers.iter().map(|s| s.key.as_str()))
        || !unique(cfg.ssh_hosts.iter().map(|s| s.id.as_str()))
        || !unique(cfg.adb_devices.iter().map(|s| s.id.as_str()))
        || !unique(cfg.scripts.iter().map(|s| s.id.as_str()))
        || !unique(cfg.saved_commands.iter().map(|s| s.id.as_str())) {
        return Err(INVALID.into());
    }
    Ok(())
}

#[cfg(test)]
mod import_fixtures {
    use super::*;

    #[test]
    fn startup_accepts_historical_typed_server_arrays() {
        let array = r#"[{"key":"demo","name":"Demo","command":"demo"}]"#;
        assert_eq!(parse_saved_settings(array).unwrap().servers[0].key, "demo");
        assert!(parse_saved_settings(r#"{"mcpServers":{"demo":{"command":"demo"}}}"#).is_err());
        assert!(parse_saved_settings(r#"[{"key":"demo","name":"Demo","command":"demo","port":70000}]"#).is_err());
    }

    #[test]
    fn accepts_the_supported_legacy_shapes_and_roundtrips() {
        for input in [
            r#"{"servers":[{"key":"a","name":"A","command":"echo"}],"theme":"dark"}"#,
            r#"[{"key":"a","name":"A","command":"echo"}]"#,
            r#"{"servers":{"a":{"command":"echo"}}}"#,
            r#"{"mcpServers":{"a":{"command":"echo","args":["example"]}}}"#,
            r#"{"a":{"type":"http","url":"https://example.invalid"}}"#,
            r#"{"name":"A","command":"echo"}"#,
        ] {
            let (cfg, _) = parse_import(input).unwrap();
            assert_eq!(cfg.servers.len(), 1);
            let serialized = serde_json::to_value(cfg).unwrap();
            let (restored, _) = parse_import(&serialized.to_string()).unwrap();
            assert_eq!(serde_json::to_value(restored).unwrap(), serialized);
        }
    }

    #[test]
    fn unknown_settings_follow_their_owner_not_its_array_position() {
        let mut cfg: ConfigFile = serde_json::from_str(r#"{
            "future":{"tag":"opaque-fixture"},
            "remote_desktop":{"future_toggle":true},
            "servers":[{"key":"a","name":"A","command":"echo","custom":1},
                       {"key":"b","name":"B","command":"echo","custom":2}]
        }"#).unwrap();
        assert!(!format!("{cfg:?}").contains("opaque-fixture"));
        cfg.servers.remove(0);
        let saved = serde_json::to_value(cfg).unwrap();
        assert_eq!(saved["future"]["tag"], "opaque-fixture");
        assert_eq!(saved["remote_desktop"]["future_toggle"], true);
        assert_eq!(saved["servers"][0]["custom"], 2);
        assert!(saved["servers"].get(1).is_none());
    }

    #[test]
    fn rejects_partial_or_ambiguous_imports() {
        for input in [
            r#"{"servers":[],"ssh_hosts":[{}]}"#,
            r#"{"mcpServers":{"a":{"command":"echo"},"b":42}}"#,
            r#"{"servers":{"a":{"command":"echo","port":65536}}}"#,
            r#"{"servers":[{"key":"a","name":"one","command":"echo"},{"key":"a","name":"two","command":"echo"}]}"#,
        ] { assert!(parse_import(input).is_err()); }
    }
}

pub fn parse_server_json_value(key: &str, val: &serde_json::Value) -> Option<ServerConfig> {
    // 1. If it directly deserializes as ServerConfig and has content
    if let Ok(mut cfg) = serde_json::from_value::<ServerConfig>(val.clone()) {
        if !cfg.name.is_empty() || !cfg.command.is_empty() || cfg.url.is_some() {
            if cfg.key.trim().is_empty() {
                cfg.key = key.to_string();
            }
            if cfg.name.trim().is_empty() {
                let mut chars = key.chars();
                cfg.name = match chars.next() {
                    None => "Server".to_string(),
                    Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
                };
            }
            if cfg.command.is_empty()
                && (cfg.server_type.as_deref() == Some("http") || cfg.url.is_some())
            {
                if let Some(u) = &cfg.url {
                    let mut h_args = String::new();
                    for (hk, hv) in &cfg.headers {
                        h_args.push_str(&format!(" -H \"{}: {}\"", hk, hv));
                    }
                    cfg.command = format!("curl -i{} {}", h_args, u);
                }
            }
            if cfg.links.is_empty() {
                if let Some(u) = &cfg.url {
                    cfg.links.push(CustomLink {
                        label: "MCP Endpoint".to_string(),
                        url: u.clone(),
                    });
                }
            }
            if cfg.actions.is_empty()
                && !cfg.command.is_empty()
                && (cfg.server_type.as_deref() == Some("http") || cfg.url.is_some())
            {
                cfg.actions.push(CustomAction {
                    label: "Test Ping".to_string(),
                    command: cfg.command.clone(),
                });
            }
            return Some(cfg);
        }
    }

    let srv_obj = val.as_object()?;

    let server_type = srv_obj
        .get("type")
        .and_then(|t| t.as_str())
        .map(|s| s.to_string());
    let url = srv_obj
        .get("url")
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());

    let mut headers = HashMap::new();
    if let Some(h_obj) = srv_obj.get("headers").and_then(|h| h.as_object()) {
        for (hk, hv) in h_obj {
            let hv_str = if let Some(s) = hv.as_str() {
                s.to_string()
            } else {
                hv.to_string()
            };
            headers.insert(hk.clone(), hv_str);
        }
    }

    let mut env = HashMap::new();
    if let Some(e_obj) = srv_obj.get("env").and_then(|e| e.as_object()) {
        for (ek, ev) in e_obj {
            let ev_str = if let Some(s) = ev.as_str() {
                s.to_string()
            } else {
                ev.to_string()
            };
            env.insert(ek.clone(), ev_str);
        }
    }
    for (hk, hv) in &headers {
        let env_key = hk.to_uppercase().replace('-', "_");
        env.entry(env_key).or_insert_with(|| hv.clone());
    }

    let mut command = srv_obj
        .get("command")
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();
    if let Some(args) = srv_obj.get("args").and_then(|a| a.as_array()) {
        for arg in args {
            if let Some(s) = arg.as_str() {
                if !command.is_empty() {
                    command.push(' ');
                }
                command.push_str(s);
            }
        }
    }

    let is_http = server_type.as_deref() == Some("http")
        || server_type.as_deref() == Some("sse")
        || url.is_some();

    if command.trim().is_empty() && is_http {
        if let Some(u) = &url {
            let mut h_args = String::new();
            for (hk, hv) in &headers {
                h_args.push_str(&format!(" -H \"{}: {}\"", hk, hv));
            }
            command = format!("curl -i{} {}", h_args, u);
        }
    }

    if command.trim().is_empty() && url.is_none() {
        return None;
    }

    let raw_name = srv_obj.get("name").and_then(|n| n.as_str()).unwrap_or(key);
    let mut name_chars = raw_name.chars();
    let name = match name_chars.next() {
        None => "Server".to_string(),
        Some(f) => f.to_uppercase().collect::<String>() + name_chars.as_str(),
    };

    let group = srv_obj
        .get("group")
        .and_then(|g| g.as_str())
        .unwrap_or(if is_http { "MCP" } else { "General" })
        .to_string();
    let port = srv_obj.get("port").and_then(|p| p.as_u64()).unwrap_or(0) as u16;

    let mut links = Vec::new();
    if let Some(u) = &url {
        links.push(CustomLink {
            label: "MCP Endpoint".to_string(),
            url: u.clone(),
        });
    }

    let mut actions = Vec::new();
    if is_http && !command.is_empty() {
        actions.push(CustomAction {
            label: "Test Ping".to_string(),
            command: command.clone(),
        });
        if let Some(u) = &url {
            let mut h_args = String::new();
            for (hk, hv) in &headers {
                h_args.push_str(&format!(" -H \"{}: {}\"", hk, hv));
            }
            actions.push(CustomAction {
                label: "List Tools".to_string(),
                command: format!(
                    "curl -i -X POST -H \"Content-Type: application/json\"{} -d '{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}}' {}",
                    h_args, u
                ),
            });
        }
    }

    Some(ServerConfig {
        key: key.to_string(),
        name,
        cwd: srv_obj
            .get("cwd")
            .and_then(|c| c.as_str())
            .unwrap_or(".")
            .to_string(),
        command,
        stop_command: srv_obj
            .get("stop_command")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string(),
        port,
        group,
        own_console: false,
        auto_restart: false,
        autostart: false,
        env,
        actions,
        links,
        server_type: if is_http {
            Some("http".to_string())
        } else {
            server_type
        },
        url,
        extra: ExtraFields::default(),
        headers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_defaults_remote_desktop_safety_settings() {
        let config: ConfigFile = serde_json::from_str(r#"{"servers":[]}"#).unwrap();
        assert_eq!(
            config.remote_desktop.default_quality,
            crate::remote_desktop::profile::Quality::Auto
        );
        assert_eq!(
            config.remote_desktop.default_clipboard,
            crate::remote_desktop::profile::Clipboard::Both
        );
        assert_eq!(
            config.remote_desktop.default_scaling,
            crate::remote_desktop::profile::Scaling::Fit
        );
        assert!(config.remote_desktop.default_auto_reconnect);
        assert!(!config.remote_desktop.show_live_fps);
        assert!(config.remote_desktop.clipboard_images);
        assert_eq!(config.remote_desktop.clipboard_image_limit_mb, 16);
        assert!(config.remote_desktop.warn_unencrypted_vnc);
        assert!(config.remote_desktop.screenshot_folder.is_none());
        assert!(config.remote_desktop.recording_folder.is_none());
        assert!(config.remote_desktop.ffmpeg_path.is_none());
        assert_eq!(config.remote_desktop.recording_fps, 30);
        assert_eq!(config.remote_desktop.recording_format, RemoteRecordingFormat::Mp4);
        assert!(!config.remote_desktop.copy_screenshots_to_clipboard);
    }

    #[test]
    fn test_parse_stitch_mcp_schema() {
        let json_snippet = r#"{
            "type": "http",
            "url": "https://stitch.googleapis.com/mcp",
            "headers": {
                "X-Goog-Api-Key": "YOUR_API_KEY"
            }
        }"#;
        let val: serde_json::Value = serde_json::from_str(json_snippet).unwrap();
        let cfg = parse_server_json_value("stitch", &val).expect("Should parse stitch config");

        assert_eq!(cfg.key, "stitch");
        assert_eq!(cfg.name, "Stitch");
        assert_eq!(cfg.group, "MCP");
        assert_eq!(cfg.server_type.as_deref(), Some("http"));
        assert_eq!(cfg.url.as_deref(), Some("https://stitch.googleapis.com/mcp"));
        assert_eq!(
            cfg.headers.get("X-Goog-Api-Key").map(|s| s.as_str()),
            Some("YOUR_API_KEY")
        );
        assert!(cfg.command.contains("curl -i"));
        assert!(cfg.command.contains("X-Goog-Api-Key"));
        assert_eq!(cfg.links.len(), 1);
        assert_eq!(cfg.links[0].label, "MCP Endpoint");
        assert_eq!(cfg.links[0].url, "https://stitch.googleapis.com/mcp");
        assert!(cfg.actions.iter().any(|a| a.label == "Test Ping"));
        assert!(cfg.actions.iter().any(|a| a.label == "List Tools"));
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn legacy_settings_are_not_read_or_replaced_under_a_vault() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join("profile");
    let path = profile.join("servers.json");
    let alias = home.path().join("alias.json");
    let settings = ConfigFile::default();
    settings.save_to_file(&path).unwrap();
    symlink(&path, &alias).unwrap();
    settings.save_to_file(&alias).unwrap();
    assert!(ConfigFile::try_load_from_file(&path).is_ok());
    let previous = fs::read(&path).unwrap();
    fs::create_dir(profile.join(".launcher-vault")).unwrap();
    for location in [&path, &alias] {
        assert!(ConfigFile::try_load_from_file(location).is_err());
        assert!(settings.save_to_file(location).is_err());
    }
    assert_eq!(previous, fs::read(path).unwrap());
}
