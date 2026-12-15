//! ADB (Android Debug Bridge) Management Suite & Device Controller.
//!
//! Provides comprehensive enterprise controls for Android devices:
//! - Device discovery (USB & Wireless TCP/IP)
//! - Real-time device telemetry & hardware status
//! - Screen mirroring integration (scrcpy) with fine-tuned video parameters
//! - Bidirectional clipboard sharing & live text injection
//! - Interactive shell terminal access with logcat & system presets
//! - Remote storage explorer, file transfer (push/pull), and APK package installer
//! - Firmware & Recovery toolkits (OTA sideload, fastboot flashing, reboot targets, bugreports)
//! - Hardware input simulation (power, volume, navigation, screenshot capture)

use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

include!("../../shared/adb/models.rs");

impl AdbCallType {
    pub fn label(&self) -> &'static str {
        match self {
            AdbCallType::Incoming => "Incoming",
            AdbCallType::Outgoing => "Outgoing",
            AdbCallType::Missed => "Missed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbCallLogEntry {
    pub id: String,
    pub number: String,
    pub name: String,
    pub call_type: AdbCallType,
    pub time_str: String,
    pub duration_str: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbSmsMessage {
    pub id: String,
    pub address: String,
    pub contact_name: String,
    pub text: String,
    pub time_str: String,
    pub is_outgoing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbPhotoItem {
    pub name: String,
    pub path: String,
    pub size_str: String,
    pub date_str: String,
}

fn find_platform_tool(name: &str) -> Option<std::path::PathBuf> {
    let executable = format!("{name}.exe");
    let local = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
    let mut directories: Vec<_> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .into_iter()
        .filter_map(std::env::var_os)
        .filter(|path| !path.is_empty())
        .map(|path| std::path::PathBuf::from(path).join("platform-tools"))
        .collect();
    if let Some(local) = local {
        directories.push(local.join("Android").join("Sdk").join("platform-tools"));
        let winget = local.join("Microsoft").join("WinGet");
        directories.extend(winget_platform_tool_dirs(&winget));
        directories.push(winget.join("Links"));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let winget = std::path::PathBuf::from(program_files).join("WinGet");
        directories.extend(winget_platform_tool_dirs(&winget));
        directories.push(winget.join("Links"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        directories.extend(std::env::split_paths(&path).filter(|directory| directory.is_absolute()));
    }
    directories
        .into_iter()
        .map(|directory| directory.join(&executable))
        .find(|path| path.is_file())
}

fn winget_platform_tool_dirs(root: &Path) -> impl Iterator<Item = std::path::PathBuf> {
    std::fs::read_dir(root.join("Packages")).into_iter().flatten().filter_map(|entry| {
        let entry = entry.ok()?;
        entry.file_name().to_str()?.starts_with("Google.PlatformTools_")
            .then(|| entry.path().join("platform-tools"))
    })
}

fn platform_tool_command(name: &str) -> Command {
    let mut command = Command::new(find_platform_tool(name).unwrap_or_else(|| name.into()));
    crate::commands::hide_console(&mut command);
    command
}

fn adb_command() -> Command {
    platform_tool_command("adb")
}

/// Executes an adb command with optional device serial target.
pub fn adb_cmd(serial: Option<&str>, args: &[&str]) -> Result<String, String> {
    let mut cmd = adb_command();
    if let Some(s) = serial {
        if !s.is_empty() {
            cmd.arg("-s").arg(s);
        }
    }
    cmd.args(args);
    cmd.stdin(Stdio::null());

    match cmd.output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            if out.status.success() {
                Ok(stdout.trim().to_string())
            } else {
                let err = if !stderr.trim().is_empty() {
                    stderr.trim().to_string()
                } else if !stdout.trim().is_empty() {
                    stdout.trim().to_string()
                } else {
                    format!(
                        "Command exited with code {}",
                        out.status.code().unwrap_or(-1)
                    )
                };
                Err(err)
            }
        }
        Err(e) => Err(format!("Failed to execute adb: {}", e)),
    }
}

fn parse_android_df_line(line: &str) -> Option<(String, u64, u64)> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 6 {
        return None;
    }
    Some((
        fields.last()?.to_string(),
        fields.get(1)?.parse().ok()?,
        fields.get(3)?.parse().ok()?,
    ))
}

fn parse_sim_slots(
    operator: &str,
    state: &str,
    network_type: &str,
    numeric: &str,
    country: &str,
) -> Vec<AdbSimSlot> {
    let values = [operator, state, network_type, numeric, country].map(|value| {
        value
            .split(',')
            .map(str::trim)
            .map(str::to_string)
            .collect::<Vec<_>>()
    });
    let count = if values
        .iter()
        .any(|items| items.iter().any(|item| !item.is_empty()))
    {
        values.iter().map(Vec::len).max().unwrap_or(0).min(2)
    } else {
        0
    };
    (0..count)
        .map(|index| AdbSimSlot {
            slot: index + 1,
            operator: values[0].get(index).cloned().unwrap_or_default(),
            state: values[1].get(index).cloned().unwrap_or_default(),
            network_type: values[2].get(index).cloned().unwrap_or_default(),
            numeric: values[3].get(index).cloned().unwrap_or_default(),
            country: values[4].get(index).cloned().unwrap_or_default(),
        })
        .collect()
}

pub fn setup_platform_tools() -> Result<Vec<AdbDeviceInfo>, String> {
    let mut check = adb_command();
    if !check.arg("version").output().is_ok_and(|output| output.status.success()) {
        let mut installer = Command::new("winget.exe");
        crate::commands::hide_console(&mut installer);
        let output = installer
            .args(["install", "--id", "Google.PlatformTools", "--exact", "--source", "winget",
                "--scope", "user", "--disable-interactivity", "--accept-source-agreements"])
            .output()
            .map_err(|error| format!("Could not start Windows Package Manager: {error}"))?;
        if !output.status.success() && !adb_command().arg("version").output().is_ok_and(|check| check.status.success()) {
            let detail = String::from_utf8_lossy(&output.stdout);
            return Err(format!("Could not install Android SDK Platform-Tools. {}", detail.trim()));
        }
    }
    scan_devices()
}

/// Returns attached devices for callers that treat detection as optional.
pub fn list_devices() -> Vec<AdbDeviceInfo> {
    scan_devices().unwrap_or_default()
}

/// Parses output from `adb devices -l` and returns all attached devices.
pub fn scan_devices() -> Result<Vec<AdbDeviceInfo>, String> {
    let mut devices = Vec::new();
    let output = adb_cmd(None, &["devices", "-l"])?;

    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with("* daemon") {
            continue;
        }

        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }

        let serial = parts[0].to_string();
        let state = parts[1].to_string();

        let mut product = String::new();
        let mut model = String::new();
        let mut device = String::new();
        let mut transport_id = String::new();

        for p in &parts[2..] {
            if let Some(val) = p.strip_prefix("product:") {
                product = val.to_string();
            } else if let Some(val) = p.strip_prefix("model:") {
                model = val.replace('_', " ");
            } else if let Some(val) = p.strip_prefix("device:") {
                device = val.to_string();
            } else if let Some(val) = p.strip_prefix("transport_id:") {
                transport_id = val.to_string();
            }
        }

        if model.is_empty() {
            model = if serial.contains(':') {
                format!("Wireless Device ({})", serial)
            } else {
                format!("USB Device ({})", serial)
            };
        }

        devices.push(AdbDeviceInfo {
            serial,
            state,
            model,
            product,
            device,
            transport_id,
        });
    }

    Ok(devices)
}

include!("../../shared/adb/network.rs");

/// Connects to a wireless ADB target (IP:Port) with robust output verification.
pub fn connect_wireless(target: &str) -> Result<String, String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("Enter an Android device address.".into());
    }
    let formatted = if !target.contains(':') {
        format!("{}:5555", target)
    } else {
        target.to_string()
    };
    match adb_cmd(None, &["connect", &formatted]) {
        Ok(out) => {
            let lower = out.to_lowercase();
            if lower.contains("failed")
                || lower.contains("cannot connect")
                || lower.contains("unable to connect")
                || lower.contains("connection refused")
            {
                Err(out)
            } else {
                Ok(out)
            }
        }
        Err(e) => Err(e),
    }
}

include!("../../shared/adb/wireless_telemetry.rs");

// Prefer global component totals; older Android versions report CPU/GPS only inside UID rows.
fn parse_power_attribution(text: &str) -> Vec<AdbPowerAttribution> {
    fn label(name: &str) -> &str {
        match name {
            "cpu" | "Cpu" => "CPU",
            "wifi" | "Wifi" => "Wi-Fi",
            "radio" | "mobile_radio" => "Cell standby",
            "gps" | "gnss" | "Gps" => "GPS",
            "sensor" | "sensors" => "Sensors",
            "bluetooth" => "Bluetooth",
            "camera" => "Camera",
            "flashlight" => "Flashlight",
            "audio" => "Audio",
            "video" => "Video",
            "screen" => "Screen",
            "wakelock" => "Wake locks",
            "phone" => "Phone",
            other => other,
        }
    }
    let mut totals = std::collections::BTreeMap::<String, f32>::new();
    let mut uid_totals = std::collections::BTreeMap::<String, f32>::new();
    let modern = text.lines().any(|line| line.trim() == "Global");
    let has_battery_states = text.contains("(on battery,");
    let mut on_battery = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if modern {
            if trimmed.starts_with("UID ") {
                break;
            }
            if trimmed.starts_with('(') {
                on_battery = trimmed.starts_with("(on battery,");
                continue;
            }
            // State subtotals partition the global total; never add both or include charger use.
            if has_battery_states && !on_battery {
                continue;
            }
            if !has_battery_states && line.len() - line.trim_start().len() > 4 {
                continue;
            }
        }
        let Some((name, rest)) = line.trim().split_once(':') else {
            continue;
        };
        if name == "Capacity" {
            continue;
        }
        let Some(mah) = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
        else {
            continue;
        };
        if name.starts_with("Uid ") {
            let mut accounted = 0.0;
            // Ignore the later "Including smearing" block: it redistributes existing power.
            if let Some((_, components)) = rest.split_once('(') {
                for component in components
                    .split(')')
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                {
                    let Some((key, value)) = component.split_once('=') else {
                        continue;
                    };
                    let Some(value) = value
                        .parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite() && *v >= 0.0)
                    else {
                        continue;
                    };
                    if key == "proportional" {
                        continue;
                    }
                    *uid_totals.entry(label(key).to_string()).or_default() += value;
                    accounted += value;
                }
            }
            if mah - accounted > 0.00001 {
                *uid_totals
                    .entry("Other apps / services".to_string())
                    .or_default() += mah - accounted;
            }
        } else {
            *totals.entry(label(name).to_string()).or_default() += mah;
        }
    }
    for (name, mah) in uid_totals {
        totals.entry(name).or_insert(mah);
    }
    totals
        .into_iter()
        .map(|(label, mah)| AdbPowerAttribution { label, mah })
        .collect()
}

// Android durations may contain days and milliseconds, with or without spaces.
fn parse_battery_time(line: &str) -> Option<f64> {
    let (_, rest) = line.split_once("Time on battery:")?;
    let (duration, _) = rest.split_once('(')?;
    let mut rest = duration.trim();
    let mut seconds = 0.0;
    while !rest.is_empty() {
        let end = rest.find(|c: char| !c.is_ascii_digit())?;
        let value = rest[..end].parse::<u64>().ok()? as f64;
        rest = &rest[end..];
        let (unit, scale) = [
            ("ms", 0.001),
            ("d", 86400.0),
            ("h", 3600.0),
            ("m", 60.0),
            ("s", 1.0),
        ]
        .into_iter()
        .find(|(unit, _)| rest.starts_with(unit))?;
        seconds += value * scale;
        rest = rest[unit.len()..].trim_start();
    }
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

#[cfg(test)]
mod power_time_tests {
    use super::{
        parse_android_df_line, parse_battery_time, parse_power_attribution, parse_sensor_inventory,
        parse_sensor_readings, parse_sim_slots, process_disk_rates,
    };

    #[test]
    fn parses_sim_slots_from_android_property_lists() {
        let sims = parse_sim_slots(
            "Hutch,Dialog",
            "READY,ABSENT",
            "LTE,Unknown",
            "41308,41302",
            "lk,lk",
        );
        assert_eq!(sims.len(), 2);
        assert_eq!(sims[0].operator, "Hutch");
        assert_eq!(sims[1].state, "ABSENT");
        assert_eq!(sims[1].numeric, "41302");
    }

    #[test]
    fn reads_sensor_names_and_fingerprint_feature() {
        let sensors = parse_sensor_inventory("0x0001 (handle=1) BMI270 Accelerometer | vendor\nfeature:android.hardware.fingerprint\n__FEATURES__");
        assert_eq!(
            sensors,
            ["BMI270 Accelerometer", "Fingerprint authentication"]
        );
    }

    #[test]
    fn parses_latest_sensor_event_values() {
        let dump = "Recent Sensor events:\nAmbient Light: last 50 events\n 1 (ts=1.2, wall=10-20 19:26:33.676) 5.23, 0.00, 0.00,\n 2 (ts=2.2, wall=10-20 19:26:34.431) 5.88, 0.00, 0.00,\nAccelerometer: last 50 events\n 1 (ts=3.0, wall=10-20 19:26:35.000) -0.18, -0.16, 10.17,\nActive sensors:\n";
        let readings = parse_sensor_readings(dump);
        assert_eq!(readings.len(), 2);
        assert_eq!(readings[0].values, [5.88, 0.0, 0.0]);
        assert_eq!(readings[0].time, "10-20 19:26:34.431");
        assert_eq!(readings[1].values, [-0.18, -0.16, 10.17]);
    }

    #[test]
    fn parses_android_df_rows_with_emulated_mount_aliases() {
        assert_eq!(
            parse_android_df_line("/dev/block/dm-61 237828076 201474160 36222844 85% /data/user/0"),
            Some(("/data/user/0".into(), 237828076, 36222844))
        );
        assert_eq!(
            parse_android_df_line("/dev/fuse 234000000 190000000 44000000 82% /storage/emulated"),
            Some(("/storage/emulated".into(), 234000000, 44000000))
        );
        assert_eq!(
            parse_android_df_line("Filesystem 1K-blocks Used Available Use% Mounted on"),
            None
        );
    }

    #[test]
    fn includes_uid_components_without_smearing_or_double_counting() {
        let rows = parse_power_attribution("Capacity: 5000\nUid 1000: 3 ( cpu=2 gps=1 ) Including smearing: 8 ( proportional=5 )\nCPU: 4\nWi-Fi: 0.2\nScreen: 1\nUid 1001: 0.5\nGPU: NaN");
        let values: std::collections::BTreeMap<_, _> =
            rows.into_iter().map(|r| (r.label, r.mah)).collect();
        assert_eq!(values["CPU"], 4.0);
        assert_eq!(values["GPS"], 1.0);
        assert_eq!(values["Wi-Fi"], 0.2);
        assert_eq!(values["Other apps / services"], 0.5);
        assert!(!values.contains_key("GPU"));
        assert!(!values.contains_key("Capacity"));
        let cpu = parse_power_attribution("Uid 0: 1 ( cpu=1 )\nUid u0a10: 2 ( cpu=2 )");
        assert_eq!(cpu[0].label, "CPU");
        assert_eq!(cpu[0].mah, 3.0);
    }

    #[test]
    fn parses_modern_on_battery_states_without_global_or_uid_duplicates() {
        let rows = parse_power_attribution("    Global\n    cpu: 100 apps: 90\n      (on battery, screen on)\n      cpu: 30 apps: 25\n      (on battery, screen off/doze)\n      cpu: 20 apps: 20\n      (not on battery, screen on)\n      cpu: 50 apps: 45\n  UID 1000: 90\n      cpu=90");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "CPU");
        assert_eq!(rows[0].mah, 50.0);
    }

    #[test]
    fn parses_battery_realtime_only() {
        assert_eq!(
            parse_battery_time("Time on battery: 3s 872ms (0.1%) realtime, 1s (100%) uptime"),
            Some(3.872)
        );
        assert_eq!(
            parse_battery_time("Time on battery: 1d2h3m4s5ms (10%) realtime"),
            Some(93784.005)
        );
        for value in [
            "",
            "Time on battery: 0ms (0%) realtime",
            "Time on battery: unknown (0%)",
            "Time on battery: 1x (0%)",
        ] {
            assert_eq!(parse_battery_time(value), None);
        }
    }

    #[test]
    fn computes_process_disk_rate_from_counter_deltas() {
        let mut counters = std::collections::HashMap::from([(42, (100, 200))]);
        assert!(process_disk_rates("test-device", &counters).is_empty());
        counters.insert(42, (1100, 1200));
        assert!(process_disk_rates("test-device", &counters)
            .get(&42)
            .is_some_and(|rate| *rate > 0.0));
    }
}

include!("../../shared/adb/sensor_query.rs");

include!("../../shared/adb/metrics_input.rs");

/// Takes a device screenshot and writes PNG bytes directly to the host filesystem.
pub fn take_screenshot(serial: &str, dest_path: &Path) -> Result<(), String> {
    let mut cmd = adb_command();
    if !serial.is_empty() {
        cmd.arg("-s").arg(serial);
    }
    cmd.args(["exec-out", "screencap", "-p"]);

    match cmd.output() {
        Ok(out) => {
            if out.status.success() && !out.stdout.is_empty() {
                if let Err(e) = std::fs::write(dest_path, &out.stdout) {
                    Err(format!("Failed to save screenshot: {}", e))
                } else {
                    Ok(())
                }
            } else {
                Err("Failed to capture screen: empty or error output".to_string())
            }
        }
        Err(e) => Err(format!("Failed to execute screencap: {}", e)),
    }
}

include!("../../shared/adb/clipboard_packages.rs");

/// Launches an application by package name using the Android monkey tool.
pub fn launch_app(serial: &str, package: &str) -> Result<(), String> {
    adb_cmd(
        Some(serial),
        &[
            "shell",
            "monkey",
            "-p",
            package,
            "-c",
            "android.intent.category.LAUNCHER",
            "1",
        ],
    )
    .map(|_| ())
}

/// Force-stops an application by package name.
pub fn force_stop_app(serial: &str, package: &str) -> Result<(), String> {
    adb_cmd(Some(serial), &["shell", "am", "force-stop", package]).map(|_| ())
}

/// Clears application data and cache.
pub fn clear_app_data(serial: &str, package: &str) -> Result<(), String> {
    adb_cmd(Some(serial), &["shell", "pm", "clear", package]).map(|_| ())
}

/// Uninstalls an application.
pub fn uninstall_app(serial: &str, package: &str) -> Result<(), String> {
    adb_cmd(Some(serial), &["shell", "pm", "uninstall", package]).map(|_| ())
}

/// Installs an APK from the host file system.
pub fn install_apk(serial: &str, apk_path: &Path) -> Result<String, String> {
    let path_str = apk_path.to_string_lossy().to_string();
    adb_cmd(Some(serial), &["install", "-r", "-d", &path_str])
}

/// Captures the device screen and returns raw PNG bytes in memory.
pub fn capture_screen_raw(serial: &str) -> Result<Vec<u8>, String> {
    let mut cmd = adb_command();
    if !serial.is_empty() {
        cmd.arg("-s").arg(serial);
    }
    cmd.args(["exec-out", "screencap", "-p"]);

    match cmd.output() {
        Ok(out) => {
            if out.status.success() && !out.stdout.is_empty() {
                Ok(out.stdout)
            } else {
                Err("Failed to capture screen: empty or error output".to_string())
            }
        }
        Err(e) => Err(format!("Failed to execute screencap: {}", e)),
    }
}

/// Sends a simulated tap at device coordinates (x, y).
pub fn send_tap(serial: &str, x: i32, y: i32) -> Result<(), String> {
    let xs = x.to_string();
    let ys = y.to_string();
    adb_cmd(Some(serial), &["shell", "input", "tap", &xs, &ys]).map(|_| ())
}

/// Sends a simulated swipe from (x1, y1) to (x2, y2) over duration_ms.
pub fn send_swipe(
    serial: &str,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: u32,
) -> Result<(), String> {
    let x1s = x1.to_string();
    let y1s = y1.to_string();
    let x2s = x2.to_string();
    let y2s = y2.to_string();
    let ds = duration_ms.to_string();
    adb_cmd(
        Some(serial),
        &["shell", "input", "swipe", &x1s, &y1s, &x2s, &y2s, &ds],
    )
    .map(|_| ())
}

/// Lists files in an Android directory.
pub fn list_directory(serial: &str, remote_path: &str) -> Result<Vec<AdbFileEntry>, String> {
    let clean_path = if remote_path.is_empty() {
        "/sdcard/".to_string()
    } else if remote_path.ends_with('/') {
        remote_path.to_string()
    } else {
        format!("{}/", remote_path)
    };

    let out = adb_cmd(Some(serial), &["shell", "ls", "-la", &clean_path])?;
    let mut entries = Vec::new();

    for line in out.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("total ") || trimmed.is_empty() {
            continue;
        }

        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 7 {
            continue;
        }

        let perms = parts[0];
        let is_dir = perms.starts_with('d') || perms.starts_with('l');
        let size_bytes = parts
            .get(4)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);

        // Filename is from index 7 onwards (to preserve spaces in filenames)
        // If there is a symlink "name -> target", extract the link's name
        let raw_name = parts[7..].join(" ");
        let name = if let Some((link_name, _)) = raw_name.split_once(" -> ") {
            link_name.trim().to_string()
        } else {
            raw_name
        };

        if name == "." || name == ".." {
            continue;
        }

        let modified = if parts.len() >= 7 {
            format!("{} {}", parts[5], parts[6])
        } else {
            String::new()
        };

        entries.push(AdbFileEntry {
            name,
            is_dir,
            size_bytes,
            permissions: perms.to_string(),
            modified,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

/// Lists user-browsable storage volumes, collapsing duplicate aliases of the emulated volume.
pub fn list_storage_volumes(serial: &str) -> Vec<(String, String, u64, u64)> {
    let mounts = adb_cmd(Some(serial), &["shell", "ls", "-1", "/storage"]).unwrap_or_default();
    let mut paths = vec![(
        "Internal storage".to_string(),
        "/storage/emulated/0".to_string(),
    )];
    paths.extend(
        mounts
            .lines()
            .map(str::trim)
            .filter(|name| {
                !name.is_empty()
                    && *name != "emulated"
                    && *name != "self"
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
            .map(|name| ("SD card".to_string(), format!("/storage/{name}"))),
    );
    let mut volumes = Vec::new();
    for (name, path) in paths {
        let output = adb_cmd(Some(serial), &["shell", "df", "-k", &path]).unwrap_or_default();
        if let Some(fields) = output
            .lines()
            .skip(1)
            .map(|line| line.split_whitespace().collect::<Vec<_>>())
            .find(|fields| fields.len() >= 5)
        {
            if let (Ok(total), Ok(free)) = (fields[1].parse(), fields[3].parse()) {
                volumes.push((name, path, total, free));
            }
        }
    }
    volumes
}

include!("../../shared/adb/transfers.rs");

/// Checks attached fastboot devices.
pub fn list_fastboot_devices() -> Vec<String> {
    let mut list = Vec::new();
    let mut cmd = platform_tool_command("fastboot");
    cmd.arg("devices");
    if let Ok(out) = cmd.output() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            if let Some(serial) = line.split_whitespace().next() {
                list.push(serial.to_string());
            }
        }
    }
    list
}

/// Flashes a partition image via Fastboot (e.g. `boot`, `recovery`, `init_boot`).
pub fn fastboot_flash(partition: &str, img_path: &Path) -> Result<String, String> {
    let img_str = img_path.to_string_lossy().to_string();
    let mut cmd = platform_tool_command("fastboot");
    cmd.args(["flash", partition, &img_str]);

    match cmd.output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            if out.status.success() {
                Ok(stdout.trim().to_string())
            } else {
                Err(format!("Fastboot error: {}", stderr.trim()))
            }
        }
        Err(e) => Err(format!("Failed to execute fastboot: {}", e)),
    }
}

include!("../../shared/adb/terminal_contacts.rs");

/// Requests a call once; Android may require SIM selection or device-side confirmation.
pub fn start_phone_call(serial: Option<&str>, number: &str) -> Result<String, String> {
    let target = phone_call_uri(number)?;
    let result = adb_cmd(
        serial,
        &[
            "shell",
            &format!("am start -a android.intent.action.CALL -d '{target}' -f 0x10000000 2>&1"),
        ],
    );
    match result {
        Ok(output)
            if !output.contains("Error")
                && !output.contains("Exception")
                && !output.contains("Permission Denial") =>
        {
            Ok("Call requested. Check the device for SIM selection or confirmation.".into())
        }
        result => {
            let reason = match result {
                Ok(output) | Err(output) => output,
            };
            if reason.contains("SecurityException") || reason.contains("Permission Denial") {
                let dial = adb_cmd(serial, &["shell", &format!("am start -a android.intent.action.DIAL -d '{target}' -f 0x10000000 2>&1")])?;
                if !dial.contains("Error")
                    && !dial.contains("Exception")
                    && !dial.contains("Permission Denial")
                {
                    return Ok("Dialer opened. Tap Call on the device to place the call.".into());
                }
                return Err(
                    "Android could not open the dialer. Unlock the device and try again.".into(),
                );
            }
            Err(format!(
                "Android could not start the call: {}",
                reason.lines().next().unwrap_or("Unknown error")
            ))
        }
    }
}

#[cfg(test)]
mod call_tests {
    use super::phone_call_uri;
    #[test]
    fn validates_and_encodes_phone_targets() {
        assert_eq!(
            phone_call_uri("+94 (77) 123-4567").unwrap(),
            "tel:+94771234567"
        );
        assert_eq!(phone_call_uri("*123#").unwrap(), "tel:*123%23");
        for value in ["", "+", "12+34", "12;reboot", "abc123"] {
            assert!(phone_call_uri(value).is_err());
        }
    }
}

include!("../../shared/adb/phone.rs");

/// Lists camera and gallery photos stored on device MediaStore or standard storage folders.
pub fn list_photos(serial: Option<&str>) -> Vec<AdbPhotoItem> {
    let mut items = Vec::new();

    // 1. Query Android MediaStore
    if let Ok(raw) = adb_cmd(
        serial,
        &[
            "shell",
            "content",
            "query",
            "--uri",
            "content://media/external/images/media",
        ],
    ) {
        for line in raw.lines() {
            let trimmed = line.trim();
            if !trimmed.starts_with("Row:") {
                continue;
            }

            let mut name = String::new();
            let mut path = String::new();
            let mut size_bytes: Option<u64> = None;
            let mut date_secs: Option<i64> = None;

            for token in trimmed.split(", ") {
                let kv = token.trim();
                if let Some(val) = kv.strip_prefix("_display_name=") {
                    name = val.to_string();
                } else if let Some(val) = kv.strip_prefix("_data=") {
                    path = val.to_string();
                } else if let Some(val) = kv.strip_prefix("_size=") {
                    size_bytes = val.parse::<u64>().ok();
                } else if let Some(val) = kv.strip_prefix("date_modified=") {
                    date_secs = val.parse::<i64>().ok();
                }
            }

            if !path.is_empty() {
                if name.is_empty() {
                    name = Path::new(&path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("photo.jpg")
                        .to_string();
                }

                let size_str = if let Some(bytes) = size_bytes {
                    if bytes < 1024 {
                        format!("{} B", bytes)
                    } else if bytes < 1024 * 1024 {
                        format!("{:.1} KB", bytes as f64 / 1024.0)
                    } else {
                        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
                    }
                } else {
                    "--".to_string()
                };

                let date_str = date_secs
                    .map(format_timestamp_secs)
                    .unwrap_or_else(|| "Recent".to_string());

                items.push(AdbPhotoItem {
                    name,
                    path,
                    size_str,
                    date_str,
                });
            }
        }
    }

    // 2. Fallback via file system search if MediaStore is empty
    if items.is_empty() {
        let cmd = "find /sdcard/DCIM /sdcard/Pictures /sdcard/Download -maxdepth 3 -type f \\( -iname '*.jpg' -o -iname '*.png' -o -iname '*.webp' -o -iname '*.jpeg' \\) 2>/dev/null | head -n 48";
        if let Ok(out) = adb_cmd(serial, &["shell", cmd]) {
            for line in out.lines() {
                let path = line.trim().to_string();
                if path.is_empty() {
                    continue;
                }
                let name = Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image.jpg")
                    .to_string();

                items.push(AdbPhotoItem {
                    name,
                    path,
                    size_str: "Image".to_string(),
                    date_str: "Device Photo".to_string(),
                });
            }
        }
    }

    items
}

/// Lists one newest-first MediaStore page; fallback paths use an offset cursor.
pub fn list_photos_page(
    serial: Option<&str>,
    cursor: Option<&str>,
    limit: usize,
) -> (Vec<AdbPhotoItem>, Option<String>) {
    let limit = limit.clamp(1, 100);
    let media_cursor = cursor
        .and_then(|value| value.strip_prefix("m:"))
        .and_then(|value| value.parse::<u64>().ok());
    if cursor.is_none() || media_cursor.is_some() {
        let filter = media_cursor
            .map(|id| format!("--where \"_id < {id}\" "))
            .unwrap_or_default();
        let query = format!(
            "content query --uri content://media/external/images/media --projection _id:_display_name:_data:_size:date_modified {filter}--sort \"_id DESC\" 2>&1 | head -n {}",
            limit + 1
        );
        if let Ok(raw) = adb_cmd(serial, &["shell", &query]) {
            let mut page = Vec::new();
            for line in raw
                .lines()
                .filter(|line| line.trim_start().starts_with("Row:"))
            {
                let mut id = String::new();
                let mut name = String::new();
                let mut path = String::new();
                let mut size_bytes = None;
                let mut date_secs = None;
                for token in line.trim().split(", ") {
                    let kv = token.trim();
                    if let Some(value) = kv.strip_prefix("_id=") {
                        id = value.to_string();
                    } else if let Some(value) = kv.strip_prefix("_display_name=") {
                        name = value.to_string();
                    } else if let Some(value) = kv.strip_prefix("_data=") {
                        path = value.to_string();
                    } else if let Some(value) = kv.strip_prefix("_size=") {
                        size_bytes = value.parse::<u64>().ok();
                    } else if let Some(value) = kv.strip_prefix("date_modified=") {
                        date_secs = value.parse::<i64>().ok();
                    }
                }
                if path.is_empty() {
                    continue;
                }
                if name.is_empty() {
                    name = Path::new(&path)
                        .file_name()
                        .and_then(|value| value.to_str())
                        .unwrap_or("photo.jpg")
                        .to_string();
                }
                let size_str = size_bytes
                    .map(|bytes| {
                        if bytes < 1024 {
                            format!("{bytes} B")
                        } else if bytes < 1024 * 1024 {
                            format!("{:.1} KB", bytes as f64 / 1024.0)
                        } else {
                            format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
                        }
                    })
                    .unwrap_or_else(|| "--".into());
                page.push((
                    id,
                    AdbPhotoItem {
                        name,
                        path,
                        size_str,
                        date_str: date_secs
                            .map(format_timestamp_secs)
                            .unwrap_or_else(|| "Recent".into()),
                    },
                ));
            }
            if !page.is_empty() || media_cursor.is_some() {
                let has_more = page.len() > limit;
                page.truncate(limit);
                let next = has_more.then(|| {
                    format!(
                        "m:{}",
                        page.last().map(|item| item.0.as_str()).unwrap_or("")
                    )
                });
                return (page.into_iter().map(|item| item.1).collect(), next);
            }
        }
    }

    let all = list_photos(serial);
    let offset = cursor
        .and_then(|value| value.strip_prefix("f:"))
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let items: Vec<_> = all.iter().skip(offset).take(limit).cloned().collect();
    let next = (offset + items.len() < all.len()).then(|| format!("f:{}", offset + items.len()));
    (items, next)
}

include!("../../shared/adb/media.rs");
