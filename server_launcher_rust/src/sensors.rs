use std::collections::HashMap;
use std::fs;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use sysinfo::{Components, Disks, Networks, System};

include!("../../shared/sensors/units.rs");

include!("../../shared/sensors/samples.rs");

include!("../../shared/sensors/metrics.rs");

include!("../../shared/sensors/graphics.rs");

include!("../../shared/sensors/power_supply.rs");

#[derive(Debug, Clone, Default)]
pub struct SystemSensorsSnapshot {
    // CPU
    pub cpu_brand: String,
    pub cpu_cores_physical: usize,
    pub cpu_cores_logical: usize,
    pub cpu_global_usage: f32,
    pub cpu_usage_available: bool,
    pub cpu_core_usages: Vec<Option<f32>>,
    pub cpu_frequency_mhz: u64,
    pub cpu_frequencies_mhz: Vec<u64>,
    pub cpu_power_watts: Option<f32>,
    pub cpu_power_cap_watts: Option<f32>,
    pub cpu_temp: Option<f32>,
    pub cpu_tjunction_max: Option<f32>,

    // Memory (RAM & Swap)
    pub mem_total_bytes: u64,
    pub mem_used_bytes: u64,
    pub mem_free_bytes: Option<u64>,
    pub mem_available_bytes: u64,
    pub mem_dirty_bytes: Option<u64>,
    pub mem_usage_pct: f32,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_usage_pct: f32,
    pub ram_temp: Option<f32>,
    pub memory_hw: Option<MemoryHardwareInfo>,

    // GPU & Displays
    pub gpus: Vec<GpuSensorInfo>,
    pub displays: Vec<DisplayInfo>,

    // Power & Battery
    pub power: PowerSupplyInfo,

    // Storage
    pub disks: Vec<DiskInfo>,
    pub physical_disks: Vec<PhysicalDiskInfo>,
    pub storage_temp: Option<f32>,
    pub total_disk_read_rate_bps: f64,
    pub total_disk_write_rate_bps: f64,
    pub total_disk_rates_available: bool,

    // Network
    pub networks: Vec<NetInterfaceInfo>,
    pub network_stats_available: bool,
    pub network_rates_available: bool,
    pub total_rx_rate_bps: f64,
    pub total_tx_rate_bps: f64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,

    // All temperature sensors
    pub temp_sensors: Vec<TempSensor>,
    pub fan_sensors: Vec<FanSensorInfo>,

    // Top Applications & Processes
    pub top_apps: Vec<ProcessSensorInfo>,
    pub process_count: Option<usize>,
    pub processes_collected: bool,
    pub process_network_collected: bool,
    pub process_network_supported: bool,
    pub network_details_collected: bool,

    // OS info
    pub os_name: String,
    pub os_version: String,

    // System uptime & sockets
    pub uptime_secs: u64,
    pub socket_total: usize,
    pub socket_tcp: usize,
    pub socket_udp: usize,
    pub socket_stats_available: bool,
    pub active_sockets: Vec<crate::wifi::WifiActiveSocket>,
    pub active_sockets_available: bool,

    pub hardware_access_unlocked: bool,
    pub hardware_access_error: Option<String>,
    pub hardware_access_sampled_at: Option<Instant>,
    pub timestamp: Option<Instant>,
}

impl SystemSensorsSnapshot {
    pub(crate) fn hardware_history_timestamp(&self) -> Option<Instant> {
        self.timestamp
    }
}

fn normalize_total_cpu_percent(total_usage: f32, logical_cpus: usize) -> Option<f32> {
    if logical_cpus == 0 || !total_usage.is_finite() || total_usage < 0.0 { return None; }
    let usage = total_usage / logical_cpus as f32;
    (usage <= 100.0).then_some(usage)
}

include!("../../shared/sensors/network_samples.rs");

pub struct SystemSensorsCollector {
    sys: System,
    disks: Disks,
    networks: Networks,
    components: Components,
    cached_physical_disks: Vec<PhysicalDiskInfo>,
    cached_displays: Vec<DisplayInfo>,
    last_hardware_scan: Instant,
    prev_net_rx: HashMap<String, u64>,
    prev_net_tx: HashMap<String, u64>,
    prev_net_time: Instant,
    prev_disk_stats: HashMap<String, (u64, u64)>,
    prev_disk_time: Instant,
    prev_proc_disk: HashMap<(u32, u64), (u64, u64)>,
    prev_proc_disk_time: Option<Instant>,
    prev_proc_net: HashMap<(u32, u64), (u64, u64)>,
    prev_proc_net_time: Instant,
    prev_cpu_energy: HashMap<String, (u64, u64)>,
    prev_cpu_energy_at: Option<Instant>,
    protected_data: Option<serde_json::Value>,
    protected_sampled_at: Option<Instant>,
}

impl Default for SystemSensorsCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemSensorsCollector {
    pub fn new() -> Self {
        Self::with_initial_probe(true)
    }

    pub(crate) fn with_initial_probe(probe: bool) -> Self {
        let mut sys = System::new();
        let (disks, networks, components) = if probe {
            sys.refresh_cpu_all();
            sys.refresh_memory();
            (Disks::new_with_refreshed_list(), Networks::new_with_refreshed_list(), Components::new_with_refreshed_list())
        } else {
            (Disks::new(), Networks::new(), Components::new())
        };
        let now = Instant::now();
        let prev_net_rx = networks.iter().map(|(name, net)| (name.clone(), net.total_received())).collect();
        let prev_net_tx = networks.iter().map(|(name, net)| (name.clone(), net.total_transmitted())).collect();

        Self {
            sys,
            disks,
            networks,
            components,
            cached_physical_disks: Vec::new(),
            cached_displays: Vec::new(),
            last_hardware_scan: now - Duration::from_secs(30),
            prev_net_rx,
            prev_net_tx,
            prev_net_time: now,
            prev_disk_stats: HashMap::new(),
            prev_disk_time: now,
            prev_proc_disk: HashMap::new(),
            prev_proc_disk_time: None,
            prev_proc_net: HashMap::new(),
            prev_proc_net_time: now,
            prev_cpu_energy: if probe { read_rapl_package_energy() } else { HashMap::new() },
            prev_cpu_energy_at: probe.then_some(now),
            protected_data: None,
            protected_sampled_at: None,
        }
    }

    pub fn collect(&mut self) -> SystemSensorsSnapshot {
        self.collect_with_top_apps(true, true)
    }
}

include!("../../shared/sensors/collect.rs");

include!("../../shared/sensors/disk_inventory.rs");

include!("../../shared/sensors/network.rs");

include!("../../shared/sensors/disk_stats.rs");

include!("../../shared/sensors/hwmon.rs");

fn select_cpu_temperature(current: Option<f32>, _label: &str, value: f32) -> Option<f32> {
    hottest_temperature(current, value)
}

fn categorize_sensor(label: &str, chip: &str) -> SensorCategory {
    let lower_label = label.to_lowercase();
    let lower_chip = chip.to_lowercase();

    if lower_label.contains("gpu")
        || lower_chip.contains("amdgpu")
        || lower_chip.contains("nouveau")
        || lower_chip.contains("nvidia")
        || lower_chip.contains("radeon")
    {
        SensorCategory::Gpu
    } else if lower_label.contains("cpu")
        || lower_label.contains("core")
        || lower_label.contains("package")
        || lower_label.contains("tcpu")
        || lower_label.contains("x86_pkg")
        || lower_chip.contains("coretemp")
        || lower_chip.contains("k10temp")
        || lower_chip.contains("zenpower")
    {
        SensorCategory::Cpu
    } else if lower_label.contains("sodimm")
        || lower_label.contains("dimm")
        || lower_label.contains("dram")
        || lower_label.contains("memory")
        || lower_label.contains("ram")
    {
        SensorCategory::Memory
    } else if lower_label.contains("nvme")
        || lower_label.contains("composite")
        || lower_label.contains("drive")
        || lower_label.contains("disk")
        || lower_label.contains("ssd")
        || lower_label.contains("hdd")
        || lower_chip.contains("nvme")
        || lower_chip.contains("drivetemp")
    {
        SensorCategory::Storage
    } else {
        SensorCategory::System
    }
}

include!("../../shared/sensors/temperature.rs");

include!("../../shared/sensors/rapl.rs");

include!("../../shared/sensors/frequency.rs");

#[cfg(any(target_os = "linux", test))]
fn combine_ac_states(states: &[Option<bool>]) -> Option<bool> {
    if states.contains(&Some(true)) { Some(true) }
    else if !states.is_empty() && states.iter().all(|state| *state == Some(false)) { Some(false) }
    else { None }
}

#[cfg(test)]
mod ac_state_tests {
    #[test]
    fn combines_connected_disconnected_and_unknown_adapters() {
        assert_eq!(super::combine_ac_states(&[]), None);
        assert_eq!(super::combine_ac_states(&[Some(false), Some(true)]), Some(true));
        assert_eq!(super::combine_ac_states(&[Some(false), Some(false)]), Some(false));
        assert_eq!(super::combine_ac_states(&[Some(false), None]), None);
        assert_eq!(super::combine_ac_states(&[Some(true), None]), Some(true));
    }
}

include!("../../shared/sensors/power_collect.rs");

static NVIDIA_SMI_LAST_FAILURE: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

include!("../../shared/sensors/tcp.rs");

use crate::config::SshRemoteHost;
use crate::remote::build_ssh_command;
include!("../../shared/sensors/remote.rs");

fn apply_windows_gpu_engine_counters(gpus: &mut [GpuSensorInfo], counters: &serde_json::Value) {
    for gpu in gpus.iter_mut() { gpu.engine_loads.clear(); }
    let [gpu] = gpus else { return; };
    let Some(counters) = counters.as_array() else { return; };
    let mut engines = std::collections::BTreeMap::<(String, String), f32>::new();
    for counter in counters {
        let Some(name) = counter["Name"].as_str() else { continue; };
        let Some((prefix, kind)) = name.rsplit_once("_engtype_") else { continue; };
        let Some(kind) = kind.split('_').next().filter(|kind| !kind.is_empty()) else { continue; };
        let Some((_, adapter_engine)) = prefix.split_once("_luid_") else { continue; };
        let Some((adapter, engine)) = adapter_engine.rsplit_once("_eng_") else { continue; };
        let Some(value) = counter["UtilizationPercentage"].as_f64().filter(|value| value.is_finite() && (0.0..=100.0).contains(value)) else { continue; };
        let load = engines.entry((format!("{adapter}_eng_{engine}"), kind.to_owned())).or_default();
        *load = (*load + value as f32).min(100.0);
    }
    let mut peaks = std::collections::BTreeMap::<String, f32>::new();
    for ((_, kind), load) in engines {
        peaks.entry(kind).and_modify(|peak| *peak = peak.max(load)).or_insert(load);
    }
    gpu.engine_loads = peaks.into_iter().map(|(kind, load)| (format!("{kind} busiest engine"), load)).collect();
}

fn parse_remote_windows_memory_modules(modules: &serde_json::Value) -> Option<MemoryHardwareInfo> {
    let modules = modules.as_array().filter(|modules| !modules.is_empty())?;
    let memory_type = |code| match code {
        18 => Some("DDR"), 19 => Some("DDR2"), 20 => Some("DDR2 FB-DIMM"), 24 => Some("DDR3"), 25 => Some("FBD2"),
        26 => Some("DDR4"), 27 => Some("LPDDR"), 28 => Some("LPDDR2"), 29 => Some("LPDDR3"), 30 => Some("LPDDR4"),
        32 => Some("HBM"), 33 => Some("HBM2"), 34 => Some("DDR5"), 35 => Some("LPDDR5"), 36 => Some("HBM3"), _ => None,
    };
    let form_factor = |code| match code { 7 => Some("SIMM"), 8 => Some("DIMM"), 11 => Some("RIMM"), 12 => Some("SODIMM"), 13 => Some("SRIMM"), _ => None };
    let types: std::collections::BTreeSet<_> = modules.iter().filter_map(|module| module["SMBIOSMemoryType"].as_u64().and_then(memory_type)).collect();
    let forms: std::collections::BTreeSet<_> = modules.iter().filter_map(|module| module["FormFactor"].as_u64().and_then(form_factor)).collect();
    Some(MemoryHardwareInfo {
        slot_summary: format!("{} populated modules", modules.len()),
        memory_type: types.into_iter().collect::<Vec<_>>().join(" / "),
        form_factor: forms.into_iter().collect::<Vec<_>>().join(" / "),
        module_spec: modules.iter().map(|module| {
            let mut details = Vec::new();
            if let Some(value) = module["Manufacturer"].as_str().map(str::trim).filter(|value| !value.is_empty()) { details.push(value.to_string()); }
            if let Some(value) = module["SMBIOSMemoryType"].as_u64().and_then(memory_type) { details.push(value.to_string()); }
            if let Some(speed) = module["ConfiguredClockSpeed"].as_u64().filter(|speed| *speed > 0) { details.push(format!("{speed} MHz")); }
            if let Some(capacity) = module["Capacity"].as_u64().filter(|capacity| *capacity > 0) { details.push(format_bytes(capacity)); }
            if let Some(value) = module["FormFactor"].as_u64().and_then(form_factor) { details.push(value.to_string()); }
            if let Some(value) = module["DeviceLocator"].as_str().map(str::trim).filter(|value| !value.is_empty()) { details.push(value.to_string()); }
            if details.is_empty() { "Module details unavailable".to_string() } else { details.join(" · ") }
        }).collect::<Vec<_>>().join("; "),
        topology: "Channel topology unavailable".into(),
        ..Default::default()
    })
}

fn parse_remote_network_rows(parsed: &serde_json::Value) -> Result<(Vec<NetInterfaceInfo>, bool, bool), String> {
    let interfaces = parsed["networks"].as_array().ok_or_else(|| "Remote sensor data has no network interface list".to_string())?;
    let mut networks = Vec::new();
    let mut rates_available = true;
    for row in interfaces {
        let (Some(name), Some(rx), Some(tx)) = (row["name"].as_str(), row["rx_bytes"].as_u64(), row["tx_bytes"].as_u64()) else { continue; };
        if name.is_empty() { continue; }
        let rate = |key| row[key].as_f64().filter(|value| value.is_finite() && *value >= 0.0);
        let rx_rate = rate("rx_rate");
        let tx_rate = rate("tx_rate");
        rates_available &= rx_rate.is_some() && tx_rate.is_some();
        let mut network = NetInterfaceInfo {
            name: name.to_string(), rx_bytes: rx, tx_bytes: tx,
            rx_rate_bps: rx_rate.unwrap_or(0.0), tx_rate_bps: tx_rate.unwrap_or(0.0),
            is_wireless: row["is_wireless"].as_bool(),
            link_state: parse_network_link_state(&row["link_state"]),
            mac_address: parse_network_mac(&row["mac_address"]),
            mtu: row["mtu"].as_u64().and_then(|value| u32::try_from(value).ok()).filter(|value| *value > 0),
            ipv4: parse_network_address(&row["ipv4"], true),
            ipv6: parse_network_address(&row["ipv6"], false),
            ..Default::default()
        };
        if network.is_wireless == Some(true) { apply_remote_windows_wlan(&mut network, parsed["wlan_text"].as_str(), &row["wlan"]); }
        networks.push(network);
    }
    let complete = parsed["network_stats_available"].as_bool() == Some(true)
        && (interfaces.is_empty() || networks.len() == interfaces.len());
    let rates = parsed["network_rates_available"].as_bool() == Some(true) && rates_available && complete && !networks.is_empty();
    Ok((networks, complete, rates))
}

fn parse_remote_fan_sensors(sensors: &serde_json::Value) -> Vec<FanSensorInfo> {
    sensors.as_array().into_iter().flatten().filter_map(|sensor| {
        let rpm = sensor["rpm"].as_f64().filter(|value| value.is_finite() && (0.0..=100_000.0).contains(value))? as f32;
        Some(FanSensorInfo {
            name: sensor["label"].as_str().filter(|name| !name.trim().is_empty()).unwrap_or("Fan").to_owned(),
            chip: sensor["chip"].as_str().unwrap_or("").to_owned(),
            rpm,
        })
    }).collect()
}

fn parse_remote_process_rows(parsed: &serde_json::Value, include_processes: bool) -> Result<Vec<ProcessSensorInfo>, String> {
    let rows = if include_processes {
        parsed["top_apps"].as_array().map(Vec::as_slice).ok_or_else(|| "Remote sensor data has no process list".to_string())?
    } else { &[] };
    let mut processes = Vec::new();
    for row in rows {
        let (Some(pid), Some(name), Some(memory_bytes)) = (row["pid"].as_u64(), row["name"].as_str(), row["mem_bytes"].as_u64()) else { continue; };
        let Ok(pid) = u32::try_from(pid) else { continue; };
        if pid == 0 || name.trim().is_empty() { continue; }
        let rate = |key: &str| row[key].as_f64().filter(|value| value.is_finite() && *value >= 0.0);
        let read_rate = rate("disk_read_rate");
        let write_rate = rate("disk_write_rate");
        let disk_rate = rate("disk_rate");
        let net_rate = rate("net_rate");
        let net_counters_available = row["net_counters_available"].as_bool() == Some(true)
            && row["net_rx_bytes"].as_u64().is_some() && row["net_tx_bytes"].as_u64().is_some();
        let cpu = parse_process_cpu_usage(&row["cpu"]);
        processes.push(ProcessSensorInfo {
            pid,
            start_marker: row["start_marker"].as_u64(),
            name: name.to_string(),
            cpu_usage: cpu.unwrap_or(0.0),
            cpu_usage_available: cpu.is_some(),
            memory_bytes,
            disk_read_bytes: row["disk_read_bytes"].as_u64().unwrap_or(0),
            disk_written_bytes: row["disk_write_bytes"].as_u64().unwrap_or(0),
            disk_read_rate_bps: read_rate.unwrap_or(0.0),
            disk_write_rate_bps: write_rate.unwrap_or(0.0),
            disk_rate_bps: disk_rate.unwrap_or(0.0),
            disk_rate_available: row["disk_rate_available"].as_bool() == Some(true) && read_rate.is_some() && write_rate.is_some() && disk_rate.is_some(),
            net_rx_bytes: row["net_rx_bytes"].as_u64().unwrap_or(0),
            net_tx_bytes: row["net_tx_bytes"].as_u64().unwrap_or(0),
            net_counters_available,
            net_rate_bps: net_rate.unwrap_or(0.0),
            net_rate_available: row["net_rate_available"].as_bool() == Some(true) && net_rate.is_some()
                && net_counters_available,
            status: row["status"].as_str().unwrap_or("Unknown").to_string(),
        });
    }
    Ok(processes)
}

#[cfg(test)]
mod remote_sensor_command_tests {
    #[test]
    fn scan_flag_is_an_argument_to_the_python_command() {
        assert_eq!(super::remote_sensor_command(true, true, false), "python3 - 1 1 0");
        assert_eq!(super::remote_sensor_command(false, true, true), "python3 - 0 0 1");
    }

    #[test]
    fn windows_sensor_flags_are_applied_to_the_streamed_script() {
        let script = super::remote_windows_sensor_script(true, true, true, true, true, true, true, true);
        assert!(script.contains("$collectNetworkDetails = $true"));
        assert!(script.contains("$collectProcesses = $true"));
        assert!(script.contains("function Read-ProcessSample"));
        assert!(script.contains("process_network_supported = $false"));
        assert!(script.contains("$collectGpuEngines = $true"));
        assert!(script.contains("Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine"));
        assert!(script.contains("$collectRamModules = $true"));
        assert!(script.contains("Win32_PhysicalMemory"));
        assert!(script.contains("$collectNetworkRates = $true"));
        assert!(script.contains("$collectCpuCores = $true"));
        assert!(script.contains("NumberOfCores"));
        assert!(script.contains("physical_cores = $physicalCores"));
        assert!(script.contains("$collectDiskRates = $true"));
        assert!(script.contains("$collectThermals = $true"));
        assert!(script.contains("device_id = if ($battery.DeviceID)"));
        assert!(script.contains("SensorType -eq 'Fan'"));
        assert!(script.contains("fans = $fans"));
        assert!(script.contains("LibreHardwareMonitor"));
        assert!(script.contains("Win32_PerfFormattedData_PerfDisk_PhysicalDisk"));
        assert!(script.contains("Win32_PerfFormattedData_PerfDisk_LogicalDisk"));
        assert!(script.contains("read_rate = if ($null -ne $rates)"));
        assert!(script.contains("DiskReadBytesPersec"));
        assert!(script.contains("Win32_PerfFormattedData_PerfOS_Processor"));
        assert!(script.contains("$_.Name -eq '_Total'"));
        assert!(script.contains("$totalCpu.PercentProcessorTime"));
        assert!(script.contains("index = [int]$_.Name"));
        assert!(script.contains("$cpuCoreUsages[$row.index] = $row.usage"));
        assert!(script.contains("$rxRate = $null"));
        assert!(script.contains("[int]$adapter.ifType -eq 71"));
        assert!(script.contains("netsh wlan show interfaces"));
        assert!(script.contains("[ServerLauncherWlan]::Read"));
        assert!(script.contains("WlanQueryInterface"));
        assert!(script.contains("wlan_text = $wlanText"));
        assert!(script.contains("Get-NetIPInterface -InterfaceIndex $adapter.ifIndex"));
        assert!(script.contains("mtu = $mtu"));
        assert!(super::remote_windows_sensor_command().len() < 1024);
    }

    #[test]
    fn remote_gpu_counter_collection_is_opt_in() {
        let script = super::remote_windows_sensor_script(false, false, false, false, false, false, false, false);
        assert!(script.contains("$collectGpuEngines = $false"));
        assert!(script.contains("$collectRamModules = $false"));
        assert!(script.contains("$collectNetworkRates = $false"));
        assert!(script.contains("$collectCpuCores = $false"));
        assert!(script.contains("$collectDiskRates = $false"));
        assert!(script.contains("$collectThermals = $false"));
    }

    #[test]
    fn only_missing_python_falls_back_to_the_windows_collector() {
        assert!(super::remote_python_is_missing("python3: command not found"));
        assert!(super::remote_python_is_missing("'python3' is not recognized as an internal or external command"));
        assert!(!super::remote_python_is_missing("Permission denied (publickey)"));
    }
}

#[cfg(test)]
mod remote_fan_sensor_tests {
    #[test]
    fn parses_only_finite_bounded_remote_fan_readings() {
        let fans = super::parse_remote_fan_sensors(&serde_json::json!([
            {"label":"CPU Fan", "chip":"hwmon0", "rpm":1450},
            {"label":"Stopped", "rpm":0},
            {"label":"Invalid", "rpm":100001},
            {"label":"Missing"}
        ]));
        assert_eq!(fans.len(), 2);
        assert_eq!(fans[0].name, "CPU Fan");
        assert_eq!(fans[0].rpm, 1450.0);
        assert_eq!(fans[1].rpm, 0.0);
    }
}

include!("../../shared/sensors/remote_linux.rs");

const LINUX_SENSOR_SCRIPT: &str = remote_linux_sensor_script!(
    r#"not (name.startswith("package") or name.startswith("cpu package"))"#
);

include!("../../shared/sensors/query.rs");

#[cfg(test)]
mod tests {
    #[test]
    fn cpu_summary_stays_at_the_hottest_reading() {
        use super::select_cpu_temperature as choose;
        assert_eq!(choose(None, "Core 0", 70.0), Some(70.0));
        assert_eq!(choose(Some(70.0), "Package", 50.0), Some(70.0));
        assert_eq!(choose(Some(70.0), "Core 1", 80.0), Some(80.0));
    }

    #[test]
    fn remote_windows_process_rows_keep_cpu_memory_and_identity_without_fake_io() {
        let parsed = serde_json::json!({"top_apps":[{"pid":42,"name":"worker","start_marker":1337,"cpu":7.5,"mem_bytes":2048,"status":"Unknown","net_rx_bytes":null,"net_tx_bytes":null,"net_rate":null,"net_rate_available":false,"disk_read_bytes":null,"disk_write_bytes":null,"disk_read_rate":null,"disk_write_rate":null,"disk_rate":null,"disk_rate_available":false}]});
        let rows = super::parse_remote_process_rows(&parsed, true).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].start_marker, Some(1337));
        assert_eq!(rows[0].memory_bytes, 2048);
        assert_eq!(rows[0].cpu_usage, 7.5);
        assert!(!rows[0].net_rate_available && !rows[0].disk_rate_available);
        assert!(!rows[0].net_counters_available);
    }

    #[test]
    fn remote_process_rows_preserve_reported_zero_network_counters() {
        let parsed = serde_json::json!({"top_apps":[{
            "pid":42,"name":"worker","mem_bytes":2048,"cpu":7.5,"status":"Running",
            "net_rx_bytes":0,"net_tx_bytes":0,"net_counters_available":true,
            "net_rate":0.0,"net_rate_available":true
        }]});
        let rows = super::parse_remote_process_rows(&parsed, true).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].net_counters_available && rows[0].net_rate_available);
        assert_eq!(rows[0].net_rx_bytes + rows[0].net_tx_bytes, 0);
    }

    #[test]
    fn remote_windows_wifi_details_are_matched_to_the_adapter_name() {
        let mut wifi = super::NetInterfaceInfo { name: "Wi-Fi".into(), is_wireless: Some(true), ..Default::default() };
        let text = "Name                   : Ethernet\nState                  : disconnected\n\nName                   : Wi-Fi\nState                  : connected\nSSID                   : Home\nBSSID                  : 00-11-22-33-44-55\nAuthentication         : WPA2-Personal\nChannel                : 36\nReceive rate (Mbps)    : 433.3\nTransmit rate (Mbps)   : 866.7\nSignal                 : 84%\n";
        super::apply_remote_windows_wlan(&mut wifi, Some(text), &serde_json::Value::Null);
        assert_eq!(wifi.wifi_state.as_deref(), Some("CONNECTED"));
        assert_eq!(wifi.wifi_ssid.as_deref(), Some("Home"));
        assert_eq!(wifi.wifi_bssid.as_deref(), Some("00:11:22:33:44:55"));
        assert_eq!(wifi.wifi_signal_pct, Some(84));
        assert_eq!(wifi.wifi_channel, Some(36));
        assert_eq!(wifi.wifi_rate.as_deref(), Some("RX 433.3 / TX 866.7 Mbps"));
        assert_eq!(wifi.wifi_security.as_deref(), Some("WPA2-Personal"));
    }

    #[test]
    fn remote_native_windows_wifi_fields_override_localized_fallback() {
        let parsed = serde_json::json!({
            "network_stats_available": true, "network_rates_available": false,
            "wlan_text":"Name : Wi-Fi\nState : disconnected\n",
            "networks":[{"name":"Wi-Fi","rx_bytes":1,"tx_bytes":2,"rx_rate":null,"tx_rate":null,"is_wireless":true,
                "link_state":"up","wlan":{"state":"CONNECTED","ssid":"Home","bssid":"00:11:22:33:44:55","signal_pct":84,
                    "channel":36,"rate":"RX 433.3 / TX 866.7 Mbps","security":"WPA2-Personal (CCMP)"}}]
        });
        let (networks, _, _) = super::parse_remote_network_rows(&parsed).unwrap();
        assert_eq!(networks[0].wifi_state.as_deref(), Some("CONNECTED"));
        assert_eq!(networks[0].wifi_ssid.as_deref(), Some("Home"));
        assert_eq!(networks[0].wifi_signal_pct, Some(84));
        assert_eq!(networks[0].wifi_channel, Some(36));
        assert_eq!(networks[0].wifi_rate.as_deref(), Some("RX 433.3 / TX 866.7 Mbps"));
        assert_eq!(networks[0].wifi_security.as_deref(), Some("WPA2-Personal (CCMP)"));
    }

    #[test]
    fn remote_windows_network_counters_survive_unavailable_rate_samples() {
        let parsed = serde_json::json!({
            "network_stats_available": true,
            "network_rates_available": false,
            "networks": [{
                "name": "Ethernet", "rx_bytes": 1234, "tx_bytes": 5678,
                "rx_rate": null, "tx_rate": null, "is_wireless": false,
                "link_state": "up", "mac_address": null, "mtu": null,
                "ipv4": null, "ipv6": null
            }]
        });
        let (rows, counters_available, rates_available) = super::parse_remote_network_rows(&parsed).unwrap();
        assert!(counters_available);
        assert!(!rates_available);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].rx_bytes, rows[0].tx_bytes), (1234, 5678));
        assert_eq!((rows[0].rx_rate_bps, rows[0].tx_rate_bps), (0.0, 0.0));
    }

    #[test]
    fn remote_windows_ram_inventory_uses_reported_module_metadata() {
        let memory = super::parse_remote_windows_memory_modules(&serde_json::json!([
            {"Manufacturer":"Vendor","Capacity":8589934592_u64,"ConfiguredClockSpeed":3200,"SMBIOSMemoryType":26,"FormFactor":12,"DeviceLocator":"DIMM 0"}
        ])).unwrap();
        assert_eq!(memory.slot_summary, "1 populated modules");
        assert_eq!(memory.memory_type, "DDR4");
        assert_eq!(memory.form_factor, "SODIMM");
        assert!(memory.module_spec.contains("3200 MHz") && memory.module_spec.contains("DIMM 0"));
        assert!(super::parse_remote_windows_memory_modules(&serde_json::json!([])).is_none());
    }

    #[test]
    fn remote_windows_gpu_engine_rows_are_bounded_and_multi_gpu_safe() {
        let rows = serde_json::json!([
            {"Name":"pid_1_luid_0x1_phys_0_eng_0_engtype_3D","UtilizationPercentage":35.0},
            {"Name":"pid_2_luid_0x1_phys_0_eng_0_engtype_3D","UtilizationPercentage":25.0},
            {"Name":"pid_3_luid_0x1_phys_0_eng_0_engtype_Copy","UtilizationPercentage":70.0},
            {"Name":"bad","UtilizationPercentage":100.0}
        ]);
        let mut gpus = vec![super::GpuSensorInfo::default()];
        super::apply_windows_gpu_engine_counters(&mut gpus, &rows);
        assert_eq!(gpus[0].engine_loads, vec![("3D busiest engine".into(), 60.0), ("Copy busiest engine".into(), 70.0)]);
        gpus.push(super::GpuSensorInfo::default());
        super::apply_windows_gpu_engine_counters(&mut gpus, &rows);
        assert!(gpus.iter().all(|gpu| gpu.engine_loads.is_empty()));
    }

    #[test]
    fn memory_summary_uses_hottest_sensor_independent_of_order() {
        assert_eq!(super::hottest_temperature(Some(43.0), 51.0), Some(51.0));
        assert_eq!(super::hottest_temperature(Some(51.0), 43.0), Some(51.0));
        assert_eq!(super::hottest_temperature(None, 43.0), Some(43.0));
    }
    #[test]
    fn socket_stats_require_all_reported_counters() {
        assert_eq!(parse_socket_stats("sockets: used 20\nTCP: inuse 7 orphan 1\nUDP: inuse 2\n"), Some((20, 7, 2)));
        assert_eq!(parse_socket_stats("sockets: used 20\nTCP: inuse invalid\n"), None);
    }

    #[test]
    fn active_socket_rows_preserve_empty_success_and_drop_malformed_rows() {
        assert!(parse_active_sockets(&serde_json::json!([])).is_some_and(|rows| rows.is_empty()));
        let rows = parse_active_sockets(&serde_json::json!([
            {"process":"sshd", "proto":"TCP", "port":":22", "status":"LISTEN"},
            {"process":"", "proto":"TCP", "port":":22", "status":"LISTEN"}
        ])).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(parse_active_sockets(&serde_json::json!([{"process":""}])).is_none());
        assert!(parse_active_sockets(&serde_json::Value::Null).is_none());
    }

    use super::*;
    #[test]
    fn unlock_reports_actual_metrics_instead_of_unconditional_success() {
        assert!(protected_hardware_summary(&serde_json::json!({"cpu_watts":null,"gpus":[],"memory":[],"notes":["No usable counters"]})).unwrap_err().contains("No usable counters"));
        assert!(protected_hardware_summary(&serde_json::json!({"cpu_watts":0.0,"gpus":[],"memory":[]})).unwrap().contains("CPU power available"));
        assert!(protected_hardware_summary(&serde_json::json!({"cpu_watts":null,"gpus":[],"memory":[{"kind":"DDR4"}]})).unwrap().contains("1 RAM module"));
    }


    #[test]
    fn protected_readings_match_devices_and_preserve_unknown_fields() {
        let mut snapshot = SystemSensorsSnapshot::default();
        snapshot.gpus.push(GpuSensorInfo { device_path: "/pci/intel".into(), ..Default::default() });
        snapshot.gpus.push(GpuSensorInfo { device_path: "/pci/other".into(), ..Default::default() });
        apply_protected_hardware(&mut snapshot, &serde_json::json!({
            "cpu_watts": 3.25,
            "gpus": [{"device":"/pci/intel", "engines":{"Render/3D":12.5,"Copy":0.0}, "watts":0.4}],
            "memory":[{"size":"8192 MB","kind":"DDR4","speed":"2400 MT/s","locator":"DIMM A"}]
        }));
        assert_eq!(snapshot.cpu_power_watts, Some(3.25));
        assert_eq!(snapshot.gpus[0].load_pct, None);
        assert!(snapshot.gpus[0].engine_loads.iter().any(|(name, load)| name == "Render/3D" && *load == 12.5));
        assert_eq!(snapshot.gpus[1].load_pct, None);
        assert_eq!(snapshot.gpus[0].mem_used_mb, None);
        let memory = snapshot.memory_hw.unwrap();
        assert_eq!(memory.slot_summary, "1 populated modules");
        assert_eq!(memory.memory_type, "DDR4");
        assert!(memory.topology.contains("unavailable"));
    }


    #[test]
    fn multiple_battery_charge_is_capacity_weighted() {
        let first = BatteryInfo { capacity_pct: Some(100.0), energy_full_wh: Some(80.0), ..Default::default() };
        let second = BatteryInfo { capacity_pct: Some(0.0), energy_full_wh: Some(20.0), ..Default::default() };
        assert_eq!(reported_battery_charge(&[first.clone(), second.clone()]), Some(80.0));
        assert_eq!(reported_battery_charge(&[first, BatteryInfo { energy_full_wh: None, ..second }]), None);
    }

    #[test]
    fn unknown_battery_charge_is_distinct_from_empty() {
        let mut battery = BatteryInfo::default();
        assert_eq!(reported_battery_charge(&[battery.clone()]), None);
        battery.capacity_pct = Some(0.0);
        assert_eq!(reported_battery_charge(&[battery.clone()]), Some(0.0));
        assert_eq!(reported_battery_charge(&[battery, BatteryInfo::default()]), None);
        assert_eq!(reported_battery_charge(&[]), None);
    }



    #[test]
    fn test_format_bytes() {
        assert_eq!(format_bytes(500), "500 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1024 * 1024 * 5), "5.0 MB");
        assert_eq!(format_bytes(1024 * 1024 * 1024 * 16), "16.0 GB");
    }

    #[test]
    fn test_format_rate() {
        assert_eq!(format_rate(500.0), "500 B/s");
        assert_eq!(format_rate(1024.0 * 250.0), "250.0 KB/s");
        assert_eq!(format_rate(1024.0 * 1024.0 * 12.5), "12.5 MB/s");
    }

    #[test]
    fn parses_and_aggregates_process_tcp_counters() {
        let output = concat!(
            "ESTAB 0 0 a b users:((\"app\",pid=42,fd=3)) bytes_sent:120 bytes_received:80\n",
            "ESTAB 0 0 a b users:((\"app\",pid=42,fd=4)) bytes_sent:30 bytes_received:20\n",
            "ESTAB 0 0 a b users:((\"idle\",pid=43,fd=5)) bytes_sent:0 bytes_received:0\n",
            "ESTAB 0 0 a b bytes_sent:999 bytes_received:999\n",
        );
        let counters = parse_process_tcp_counters(output);
        assert_eq!(counters.get(&42), Some(&(100, 150)));
        assert_eq!(counters.get(&43), Some(&(0, 0)));
        assert_eq!(counters.len(), 1);
    }

    #[test]
    fn test_sensor_categorization() {
        assert_eq!(categorize_sensor("Package id 0", "coretemp"), SensorCategory::Cpu);
        assert_eq!(categorize_sensor("GPU Core", "sysinfo"), SensorCategory::Gpu);
        assert_eq!(categorize_sensor("Core", "amdgpu"), SensorCategory::Gpu);
        assert_eq!(categorize_sensor("Core 0", "coretemp"), SensorCategory::Cpu);
        assert_eq!(millidegrees_to_celsius(100.0), 0.1);
        assert_eq!(millidegrees_to_celsius(-100.0), -0.1);
        assert_eq!(millidegrees_to_celsius(61000.0), 61.0);
        assert_eq!(parse_reported_temperature(&serde_json::json!(0)), Some(0.0));
        assert_eq!(parse_reported_temperature(&serde_json::Value::Null), None);
        assert_eq!(parse_reported_temperature(&serde_json::json!(999)), None);
        assert_eq!(categorize_sensor("SODIMM", "dell_smm"), SensorCategory::Memory);
        assert_eq!(categorize_sensor("Composite", "nvme"), SensorCategory::Storage);
        assert_eq!(categorize_sensor("amdgpu edge", "amdgpu"), SensorCategory::Gpu);
        assert_eq!(categorize_sensor("temp1", "acpitz"), SensorCategory::System);
    }

    #[test]
    fn test_sensors_collector_creation() {
        let mut collector = SystemSensorsCollector::new();
        let snap = collector.collect();
        assert!(!snap.cpu_brand.is_empty());
        assert!(snap.mem_total_bytes > 0);
        assert!(!snap.cpu_core_usages.is_empty());
        assert!(!snap.cpu_frequencies_mhz.is_empty() || snap.cpu_frequency_mhz > 0);
    }

    #[test]
    fn test_power_supply_collection() {
        let ps = collect_power_supply();
        // Just verify it runs without crashing and creates a valid struct
        if let Some(pct) = ps.total_battery_pct {
            assert!(pct >= 0.0 && pct <= 100.0);
        }
    }

    #[test]
    fn test_base_physical_disk_detection() {
        assert!(is_base_physical_disk("sda"));
        assert!(is_base_physical_disk("nvme0n1"));
        assert!(is_base_physical_disk("vda"));
        assert!(!is_base_physical_disk("sda1"));
        assert!(!is_base_physical_disk("nvme0n1p1"));
        assert!(!is_base_physical_disk("loop0"));
        assert!(!is_base_physical_disk("zram0"));
        assert!(!is_base_physical_disk("dm-0"));
    }

    #[test]
    fn test_disk_info_and_rates() {
        let mut collector = SystemSensorsCollector::new();
        let snap = collector.collect();
        // Ensure rates are valid non-negative floats
        assert!(snap.total_disk_read_rate_bps >= 0.0);
        assert!(snap.total_disk_write_rate_bps >= 0.0);
        for d in &snap.disks {
            assert!(d.read_rate_bps >= 0.0);
            assert!(d.write_rate_bps >= 0.0);
        }
        for pd in &snap.physical_disks {
            assert!(pd.read_rate_bps >= 0.0);
            assert!(pd.write_rate_bps >= 0.0);
        }
    }

    #[test]
    fn test_top_apps_collection_and_cpu_power() {
        let mut collector = SystemSensorsCollector::new();
        let snap = collector.collect();

        if let Some(watts) = snap.cpu_power_watts {
            assert!(watts.is_finite() && watts >= 0.0);
        }
        #[cfg(not(windows))]
        assert!(snap.memory_hw.is_none(), "Unknown module topology must not be guessed");

        // Top apps should have running processes
        assert!(!snap.top_apps.is_empty(), "top_apps should not be empty on a running system");
        for app in &snap.top_apps {
            assert!(app.pid > 0);
            assert!(app.cpu_usage >= 0.0);
            assert!(app.disk_read_rate_bps >= 0.0);
            assert!(app.disk_write_rate_bps >= 0.0);
            assert!(app.disk_rate_bps >= 0.0);
            assert!(app.net_rate_bps >= 0.0);
            assert!(!app.status.is_empty());
        }
    }
}

#[cfg(target_os = "linux")]
pub fn read_protected_hardware() -> Result<serde_json::Value, String> {
    use std::os::unix::fs::MetadataExt;

    const HELPER: &str = "/usr/libexec/server-launcher-sensors";
    let installed = fs::symlink_metadata(HELPER).is_ok_and(|file| {
        file.is_file() && file.uid() == 0 && file.mode() & 0o022 == 0 && file.mode() & 0o111 != 0
    });
    if !installed {
        return Err("Hardware probe failed: install the Server Launcher RPM or DEB to enable system authentication.".into());
    }
    let output = Command::new("/usr/bin/timeout")
        .args(["--kill-after=2s", "60s", "/usr/bin/pkexec", "--disable-internal-agent", HELPER])
        .stdin(std::process::Stdio::null())
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| format!("Could not start hardware probe: {error}"))?;
    match output.status.code() {
        Some(0) => serde_json::from_slice(&output.stdout)
            .map_err(|error| format!("Hardware probe failed: invalid helper response: {error}")),
        Some(126) => Err("Hardware probe failed: system authentication was canceled.".into()),
        Some(124 | 137) | None => Err("Hardware probe failed: the system authentication request timed out or was interrupted.".into()),
        _ => {
            let detail = String::from_utf8_lossy(&output.stderr);
            Err(format!("Hardware probe failed: system authentication or sensor collection failed ({}). {}", output.status, detail.trim()))
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn read_protected_hardware() -> Result<serde_json::Value, String> {
    Err("Protected Linux sensor access is unavailable on this platform.".into())
}

fn apply_protected_hardware(snapshot: &mut SystemSensorsSnapshot, data: &serde_json::Value) {
    let reported = |value: &serde_json::Value| value.as_f64().filter(|value| value.is_finite() && *value >= 0.0).map(|value| value as f32);
    if snapshot.cpu_power_watts.is_none() {
        snapshot.cpu_power_watts = reported(&data["cpu_watts"]);
    }
    if let Some(readings) = data["gpus"].as_array() {
        for reading in readings {
            let Some(device) = reading["device"].as_str() else { continue; };
            if let Some(gpu) = snapshot.gpus.iter_mut().find(|gpu| !gpu.device_path.is_empty() && gpu.device_path == device) {
                gpu.engine_loads = reading["engines"].as_object().map(|engines| engines.iter().filter_map(|(name, value)|
                    reported(value).filter(|value| *value <= 100.0).map(|value| (name.clone(), value))).collect()).unwrap_or_default();
                if let Some(watts) = reported(&reading["watts"]) { gpu.power_watts = Some(watts); }
            }
        }
    }
    if let Some(modules) = data["memory"].as_array().filter(|modules| !modules.is_empty()) {
        let unique = |field: &str| modules.iter().filter_map(|module| module[field].as_str())
            .filter(|value| !value.is_empty() && *value != "Unknown").collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(" / ");
        snapshot.memory_hw = Some(MemoryHardwareInfo {
            slot_summary: format!("{} populated modules", modules.len()),
            topology: "Channel topology unavailable".into(),
            memory_type: unique("kind"), form_factor: unique("form"),
            module_spec: modules.iter().map(|module| ["size", "kind", "speed", "locator"].iter()
                .filter_map(|field| module[*field].as_str()).filter(|value| !value.is_empty()).collect::<Vec<_>>().join(" · ")).collect::<Vec<_>>().join("; "),
        });
    }
}

fn protected_hardware_summary(data: &serde_json::Value) -> Result<String, String> {
    let cpu = data["cpu_watts"].as_f64().is_some_and(|value| value.is_finite() && value >= 0.0);
    let gpus = data["gpus"].as_array().map_or(0, Vec::len);
    let modules = data["memory"].as_array().map_or(0, Vec::len);
    if !cpu && gpus == 0 && modules == 0 {
        let notes = data["notes"].as_array().map(|notes| notes.iter().filter_map(|note| note.as_str()).collect::<Vec<_>>().join("; ")).unwrap_or_default();
        return Err(format!("Hardware probe failed: authorization completed, but no CPU power, Intel GPU counters or RAM module details could be read. {}", notes));
    }
    Ok(format!("Read-only hardware: CPU power {}; {} GPU adapter(s); {} RAM module(s).", if cpu { "available" } else { "unavailable" }, gpus, modules))
}

impl SystemSensorsCollector {
    pub fn store_protected_hardware(&mut self, data: serde_json::Value) -> Result<String, String> {
        let summary = protected_hardware_summary(&data)?;
        self.protected_data = Some(data);
        self.protected_sampled_at = Some(Instant::now());
        Ok(summary)
    }

    pub fn apply_protected_hardware(&self, snapshot: &mut SystemSensorsSnapshot) {
        let Some(data) = &self.protected_data else { return; };
        snapshot.hardware_access_unlocked = true;
        snapshot.hardware_access_sampled_at = self.protected_sampled_at;
        snapshot.hardware_access_error = data["notes"].as_array().filter(|notes| !notes.is_empty()).map(|notes| notes.iter().filter_map(|note| note.as_str()).collect::<Vec<_>>().join("; "));
        apply_protected_hardware(snapshot, data);
    }
}
