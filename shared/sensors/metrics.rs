#[derive(Debug, Clone, Default)]
pub struct ProcessSensorInfo {
    pub pid: u32,
    pub start_marker: Option<u64>,
    pub name: String,
    pub cpu_usage: f32,
    pub cpu_usage_available: bool,
    pub memory_bytes: u64,
    pub disk_read_bytes: u64,
    pub disk_written_bytes: u64,
    pub disk_read_rate_bps: f64,
    pub disk_write_rate_bps: f64,
    pub disk_rate_bps: f64,
    pub disk_rate_available: bool,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub net_counters_available: bool,
    pub net_rate_bps: f64,
    pub net_rate_available: bool,
    pub status: String,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryHardwareInfo {
    pub topology: String,
    pub slot_summary: String,
    pub memory_type: String,
    pub module_spec: String,
    pub form_factor: String,
}

#[derive(Debug, Clone, Default)]
pub struct TempSensor {
    pub name: String,
    pub chip: String,
    pub temp: f32,
    pub max: Option<f32>,
    pub crit: Option<f32>,
    pub category: SensorCategory,
}

#[derive(Debug, Clone, Default)]
pub struct FanSensorInfo {
    pub name: String,
    pub chip: String,
    pub rpm: f32,
}

#[derive(Debug, Clone, Default)]
pub struct DiskInfo {
    pub name: String,
    pub mount_point: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub usage_pct: f32,
    pub read_rate_bps: f64,
    pub write_rate_bps: f64,
    pub disk_rates_available: bool,
    pub total_read_bytes: u64,
    pub total_write_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct PhysicalDiskInfo {
    pub name: String,
    pub model: String,
    pub bus_interface: String,
    pub smart_status: String,
    pub discard_supported: Option<bool>,
    pub total_bytes: u64,
    pub is_ssd: Option<bool>,
    pub partition_count: Option<usize>,
    pub partitions: Vec<DiskPartitionInfo>,
    pub read_rate_bps: f64,
    pub write_rate_bps: f64,
    pub disk_rates_available: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DiskPartitionInfo {
    pub name: String,
    pub size_bytes: u64,
    pub partition_num: u32,
}

#[derive(Debug, Clone, Default)]
pub struct NetInterfaceInfo {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_rate_bps: f64,
    pub tx_rate_bps: f64,
    pub is_wireless: Option<bool>,
    pub link_state: Option<String>,
    pub mac_address: Option<String>,
    pub mtu: Option<u32>,
    pub ipv4: Option<String>,
    pub ipv6: Option<String>,
    pub wifi_state: Option<String>,
    pub wifi_ssid: Option<String>,
    pub wifi_bssid: Option<String>,
    pub wifi_signal_pct: Option<u8>,
    pub wifi_channel: Option<u32>,
    pub wifi_rate: Option<String>,
    pub wifi_security: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct GpuSensorInfo {
    pub device_path: String,
    pub engine_loads: Vec<(String, f32)>,
    pub name: String,
    pub load_pct: Option<f32>,
    pub temp: Option<f32>,
    pub mem_used_mb: Option<u64>,
    pub mem_total_mb: Option<u64>,
    pub clock_mhz: Option<u32>,
    pub mem_clock_mhz: Option<u32>,
    pub power_watts: Option<f32>,
    pub power_limit_watts: Option<f32>,
    pub driver: String,
}

pub(crate) fn single_gpu_load(gpus: &[GpuSensorInfo]) -> Option<f32> {
    let [gpu] = gpus else { return None; };
    gpu.load_pct.filter(|load| load.is_finite() && (0.0..=100.0).contains(load))
}
