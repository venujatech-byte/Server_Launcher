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

    pub fn collect_with_top_apps(&mut self, include_top_apps: bool, include_process_network: bool) -> SystemSensorsSnapshot {
        // 1. Refresh System
        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        self.disks.refresh(false);
        self.components.refresh(false);

        let now = Instant::now();
        let inventory_due = self.last_hardware_scan.elapsed() >= Duration::from_secs(30);
        self.networks.refresh(inventory_due);
        if inventory_due {
            self.cached_physical_disks = collect_physical_disks();
            self.cached_displays = detect_displays();
            self.last_hardware_scan = now;
        }
        let elapsed_secs = (now - self.prev_net_time).as_secs_f64().max(0.1);

        // 2. CPU
        let cpu_brand = self
            .sys
            .cpus()
            .first()
            .map(|c| c.brand().to_string())
            .unwrap_or_else(|| "Unknown CPU".to_string());
        let cpu_cores_physical = System::physical_core_count().unwrap_or(0);
        let cpu_cores_logical = self.sys.cpus().len();
        let cpu_global_usage = normalize_total_cpu_percent(self.sys.global_cpu_usage(), cpu_cores_logical);
        #[cfg(target_os = "linux")]
        let cpu_core_usages: Vec<Option<f32>> = {
            let mut values = Vec::new();
            for cpu in self.sys.cpus() {
                if let Some(index) = linux_cpu_index(cpu.name()) {
                    if values.len() <= index { values.resize(index + 1, None); }
                    values[index] = Some(cpu.cpu_usage());
                }
            }
            values
        };
        #[cfg(not(target_os = "linux"))]
        let cpu_core_usages: Vec<Option<f32>> = self.sys.cpus().iter().map(|cpu| Some(cpu.cpu_usage())).collect();
        let (mut cpu_frequencies_mhz, mut cpu_power_watts, cpu_power_cap_watts) = collect_cpu_frequencies_and_power();
        let energy = read_rapl_package_energy();
        let rapl_watts = self.prev_cpu_energy_at.and_then(|sampled_at| rapl_total_power_watts(&self.prev_cpu_energy, &energy, sampled_at.elapsed().as_secs_f64()));
        self.prev_cpu_energy = energy;
        self.prev_cpu_energy_at = (!self.prev_cpu_energy.is_empty()).then_some(now);
        if let Some(watts) = rapl_watts { cpu_power_watts.get_or_insert(watts); }
        if cpu_frequencies_mhz.is_empty() {
            #[cfg(target_os = "linux")]
            for cpu in self.sys.cpus() {
                if let Some(index) = linux_cpu_index(cpu.name()) { insert_cpu_frequency(&mut cpu_frequencies_mhz, index, cpu.frequency()); }
            }
            #[cfg(not(target_os = "linux"))]
            { cpu_frequencies_mhz = self.sys.cpus().iter().map(|cpu| cpu.frequency()).collect(); }
        }
        let cpu_frequency_mhz = average_cpu_frequency(&cpu_frequencies_mhz);

        // 3. Memory
        let mem_total_bytes = self.sys.total_memory();
        let mem_used_bytes = self.sys.used_memory();
        let mem_free_bytes = if cfg!(target_os = "linux") { Some(self.sys.free_memory()) } else { None };
        let mem_available_bytes = self.sys.available_memory();
        let mem_usage_pct = if mem_total_bytes > 0 {
            (mem_used_bytes as f32 / mem_total_bytes as f32) * 100.0
        } else {
            0.0
        };

        let swap_total_bytes = self.sys.total_swap();
        let swap_used_bytes = self.sys.used_swap();
        let swap_usage_pct = if swap_total_bytes > 0 {
            (swap_used_bytes as f32 / swap_total_bytes as f32) * 100.0
        } else {
            0.0
        };

        // 4. Storage / Disks
        let disk_elapsed_secs = self.prev_disk_time.elapsed().as_secs_f64().max(0.001);
        let current_diskstats = collect_proc_diskstats();
        let disk_rates = disk_stat_rates(&self.prev_disk_stats, &current_diskstats, disk_elapsed_secs);
        self.prev_disk_stats = current_diskstats.clone();

        let mut disks = Vec::new();
        let mut total_disk_read_rate_bps = 0.0;
        let mut total_disk_write_rate_bps = 0.0;

        for d in &self.disks {
            let total = d.total_space();
            let avail = d.available_space();
            let used = total.saturating_sub(avail);
            let pct = if total > 0 {
                (used as f32 / total as f32) * 100.0
            } else {
                0.0
            };

            let raw_name = d.name().to_string_lossy().to_string();
            let clean_dev = fs::canonicalize(&raw_name).ok()
                .and_then(|p| p.file_name().map(|name| name.to_string_lossy().into_owned()))
                .unwrap_or_else(|| raw_name.trim_start_matches("/dev/").to_string());
            let fs_type = d.file_system().to_string_lossy().to_string();
            let mount_point = d.mount_point().to_string_lossy().to_string();

            // Filter out virtual, loop, snap squashfs, and pseudo filesystems
            if fs_type == "squashfs"
                || fs_type == "tmpfs"
                || fs_type == "devtmpfs"
                || fs_type == "efivarfs"
                || fs_type == "overlay"
                || fs_type == "iso9660"
                || fs_type == "cgroup2"
                || fs_type == "pstore"
                || fs_type == "bpf"
            {
                continue;
            }
            if raw_name.starts_with("/dev/loop") || raw_name == "none" || raw_name.is_empty() {
                continue;
            }

            // Deduplicate: if this block device was already registered, keep root "/" or shortest mount point
            if let Some(existing) = disks.iter_mut().find(|existing_d: &&mut DiskInfo| existing_d.name == raw_name) {
                if mount_point == "/" || (existing.mount_point != "/" && mount_point.len() < existing.mount_point.len()) {
                    existing.mount_point = mount_point;
                }
                continue;
            }

            let (read_bytes, write_bytes) = current_diskstats.get(&clean_dev).copied().unwrap_or_default();
            let (read_rate, write_rate) = disk_rates.get(&clean_dev).copied().unwrap_or_default();

            disks.push(DiskInfo {
                name: raw_name,
                mount_point,
                fs_type,
                total_bytes: total,
                available_bytes: avail,
                used_bytes: used,
                usage_pct: pct,
                read_rate_bps: read_rate,
                write_rate_bps: write_rate,
                disk_rates_available: disk_rates.contains_key(&clean_dev),
                total_read_bytes: read_bytes,
                total_write_bytes: write_bytes,
            });
        }
        // Deduplicate or sort by mount point
        disks.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));

        let mut physical_disks = self.cached_physical_disks.clone();
        // Physical and mounted views share the rates computed above, without consuming baselines.
        let total_disk_rates_available = if !physical_disks.is_empty() {
            for disk in &mut physical_disks {
                disk.disk_rates_available = false;
                if let Some(&(read, write)) = disk_rates.get(&disk.name) {
                    disk.disk_rates_available = true;
                    disk.read_rate_bps = read;
                    disk.write_rate_bps = write;
                    total_disk_read_rate_bps += read;
                    total_disk_write_rate_bps += write;
                }
            }
            physical_disks.iter().all(|disk| disk.disk_rates_available)
        } else {
            let mut seen = std::collections::HashSet::new();
            let mut available = true;
            for disk in &disks {
                let device = fs::canonicalize(&disk.name).unwrap_or_else(|_| std::path::PathBuf::from(&disk.name));
                if seen.insert(device) {
                    available &= disk.disk_rates_available;
                    total_disk_read_rate_bps += disk.read_rate_bps;
                    total_disk_write_rate_bps += disk.write_rate_bps;
                }
            }
            !seen.is_empty() && available
        };
        self.prev_disk_time = now;

        // 5. Networks
        let mut networks = Vec::new();
        let mut network_rates_available = !self.networks.is_empty();

        for (name, net) in &self.networks {
            let rx = net.total_received();
            let tx = net.total_transmitted();

            let previous = self.prev_net_rx.get(name).copied().zip(self.prev_net_tx.get(name).copied());
            network_rates_available &= network_rate_sample_available(previous, (rx, tx));
            let (prev_rx, prev_tx) = previous.unwrap_or((rx, tx));

            let rx_rate = (rx.saturating_sub(prev_rx) as f64) / elapsed_secs;
            let tx_rate = (tx.saturating_sub(prev_tx) as f64) / elapsed_secs;

            self.prev_net_rx.insert(name.clone(), rx);
            self.prev_net_tx.insert(name.clone(), tx);

            let is_wireless = {
                #[cfg(target_os = "linux")]
                {
                    Some(Path::new(&format!("/sys/class/net/{}/wireless", name)).exists()
                        || Path::new(&format!("/sys/class/net/{}/phy80211", name)).exists()
                    )
                }
                #[cfg(not(target_os = "linux"))]
                None
            };

            networks.push(NetInterfaceInfo {
                name: name.clone(),
                rx_bytes: rx,
                tx_bytes: tx,
                rx_rate_bps: rx_rate,
                tx_rate_bps: tx_rate,
                is_wireless,
                ..Default::default()
            });
        }
        self.prev_net_rx.retain(|name, _| self.networks.iter().any(|(current, _)| current == name));
        self.prev_net_tx.retain(|name, _| self.networks.iter().any(|(current, _)| current == name));
        networks.sort_by(|a, b| a.name.cmp(&b.name));
        let (total_rx_bytes, total_tx_bytes, total_rx_rate_bps, total_tx_rate_bps) = network_totals(&networks);
        let network_stats_available = !networks.is_empty();
        self.prev_net_time = now;

        // 6. Temperature Sensors (sysinfo + hwmon / thermal fallback)
        let mut temp_sensors = collect_hwmon_sensors();
        let fan_sensors = collect_hwmon_fans();

        // If hwmon didn't find anything, fallback to sysinfo components
        if temp_sensors.is_empty() {
            for c in &self.components {
                let Some(temp) = c.temperature() else { continue; };
                let label = c.label().to_string();
                let cat = categorize_sensor(&label, "sysinfo");
                temp_sensors.push(TempSensor {
                    name: label,
                    chip: "sysinfo".to_string(),
                    temp,
                    max: c.max(),
                    crit: c.critical(),
                    category: cat,
                });
            }
        }

        // Identify primary CPU, RAM, Storage, GPU temperatures
        let mut cpu_temp = None;
        let mut ram_temp = None;
        let mut storage_temp = None;

        for s in &temp_sensors {
            match s.category {
                SensorCategory::Cpu => cpu_temp = hottest_temperature(cpu_temp, s.temp),
                SensorCategory::Memory => ram_temp = hottest_temperature(ram_temp, s.temp),
                SensorCategory::Storage => storage_temp = hottest_temperature(storage_temp, s.temp),
                _ => {}
            }
        }

        // 7. GPU & Displays detection (NVIDIA / Intel / AMD / DRM)
        let gpus = detect_gpus();
        let displays = self.cached_displays.clone();

        // 8. Power Supply & Battery
        let power = collect_power_supply();

        // 9. Top Applications & Resource Consumers
        let mut top_apps = Vec::new();
        if include_top_apps {
            let proc_net_elapsed_secs = (now - self.prev_proc_net_time).as_secs_f64().max(0.1);
            let current_proc_net = if include_process_network { collect_process_tcp_counters() } else { HashMap::new() };
            self.sys.refresh_processes_specifics(
                sysinfo::ProcessesToUpdate::All,
                true,
                sysinfo::ProcessRefreshKind::nothing()
                    .without_tasks()
                    .with_cpu()
                    .with_memory()
                    .with_disk_usage()
                    .with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
            );
            let proc_disk_now = Instant::now();
            let proc_disk_elapsed = self.prev_proc_disk_time.map(|time| proc_disk_now.duration_since(time).as_secs_f64()).unwrap_or(0.0);
            let mut current_proc_disk = HashMap::new();
            let mut current_identified_net = HashMap::new();

            for (pid, proc) in self.sys.processes() {
                // Filter out OS-level threads so only actual processes are listed!
                // On Linux, sysinfo returns all kernel tasks/threads with thread_kind == Some(Userland).
                // Threads share the same address space (memory) and their CPU is already accounted for in the main process.
                if proc.thread_kind().is_some() {
                    continue;
                }

                let pid_u32 = pid.as_u32();
                let mut name = proc.name().to_string_lossy().to_string();
                if name == "exe" || name.is_empty() {
                    if let Some(exe_file) = proc.exe().and_then(|exe| exe.file_name()) {
                        name = exe_file.to_string_lossy().to_string();
                    }
                }
                let cpu_usage = proc.cpu_usage();
                let memory_bytes = proc.memory();
                let disk_usage = proc.disk_usage();
                let read_b = disk_usage.total_read_bytes;
                let written_b = disk_usage.total_written_bytes;
                let identity = (pid_u32, proc.start_time());
                let cpu_usage_available = process_cpu_sample_available(self.prev_proc_disk.contains_key(&identity), cpu_usage);
                let disk_rate_available = process_rate_available(self.prev_proc_disk.contains_key(&identity), proc_disk_elapsed);
                current_proc_disk.insert(identity, (read_b, written_b));
                let (r_rate, w_rate) = counter_rates(self.prev_proc_disk.get(&identity).copied(), (read_b, written_b), proc_disk_elapsed);
                let disk_rate_bps = r_rate + w_rate;

                let start_marker = {
                    #[cfg(target_os = "linux")]
                    { fs::read_to_string(format!("/proc/{pid_u32}/stat")).ok().and_then(|stat| parse_proc_start_marker(&stat)) }
                    #[cfg(not(target_os = "linux"))]
                    { Some(proc.start_time()) }
                };
                let (proc_net_rx, proc_net_tx) = current_proc_net.get(&pid_u32).copied().unwrap_or_default();
                let net_counters_available = include_process_network && current_proc_net.contains_key(&pid_u32);
                let previous = start_marker.filter(|_| include_process_network).and_then(|start| {
                    current_identified_net.insert((pid_u32, start), (proc_net_rx, proc_net_tx));
                    self.prev_proc_net.get(&(pid_u32, start)).copied()
                });
                let net_rate_available = process_rate_available(previous.is_some(), proc_net_elapsed_secs);
                let (rx_rate, tx_rate) = counter_rates(previous, (proc_net_rx, proc_net_tx), proc_net_elapsed_secs);
                let net_rate_bps = rx_rate + tx_rate;

                let status = format!("{:?}", proc.status());

                top_apps.push(ProcessSensorInfo {
                    pid: pid_u32,
                    start_marker,
                    name,
                    cpu_usage,
                    cpu_usage_available,
                    memory_bytes,
                    disk_read_bytes: read_b,
                    disk_written_bytes: written_b,
                    disk_read_rate_bps: r_rate,
                    disk_write_rate_bps: w_rate,
                    disk_rate_bps,
                    disk_rate_available,
                    net_rx_bytes: proc_net_rx,
                    net_tx_bytes: proc_net_tx,
                    net_counters_available,
                    net_rate_bps,
                    net_rate_available,
                    status,
                });
            }
            self.prev_proc_disk = current_proc_disk;
            self.prev_proc_disk_time = Some(proc_disk_now);
            self.prev_proc_net = current_identified_net;
            self.prev_proc_net_time = now;

            // Sort by CPU usage descending by default, then network usage, then memory
            let compare_apps = |a: &ProcessSensorInfo, b: &ProcessSensorInfo| {
                b.cpu_usage
                    .partial_cmp(&a.cpu_usage)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| (b.net_rx_bytes + b.net_tx_bytes).cmp(&(a.net_rx_bytes + a.net_tx_bytes)))
                    .then_with(|| b.memory_bytes.cmp(&a.memory_bytes))
            };
            top_apps.sort_unstable_by(compare_apps);
        }

        let uptime_secs = {
            #[cfg(target_os = "linux")]
            {
                fs::read_to_string("/proc/uptime")
                    .ok()
                    .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
                    .map(|s| s as u64)
                    .unwrap_or(0)
            }
            #[cfg(not(target_os = "linux"))]
            0
        };
        let (socket_total, socket_tcp, socket_udp, socket_stats_available) = {
            #[cfg(target_os = "linux")]
            let stats = fs::read_to_string("/proc/net/sockstat").ok().and_then(|content| parse_socket_stats(&content));
            #[cfg(not(target_os = "linux"))]
            let stats: Option<(usize, usize, usize)> = None;
            match stats {
                Some((total, tcp, udp)) => (total.max(tcp.saturating_add(udp)), tcp, udp, true),
                None => (0, 0, 0, false),
            }
        };

        let cpu_tjunction_max = detect_hardware_cpu_tjunction_max(&temp_sensors);
        let memory_hw = None;

        let mut mem_dirty_bytes = None;
        #[cfg(target_os = "linux")]
        {
            if let Ok(meminfo) = fs::read_to_string("/proc/meminfo") {
                let mut dirty_kb = 0u64;
                let mut writeback_kb = 0u64;
                let mut found = false;
                for line in meminfo.lines() {
                    if line.starts_with("Dirty:") {
                        if let Some(val) = line.split_whitespace().nth(1).and_then(|s| s.parse::<u64>().ok()) {
                            dirty_kb = val;
                            found = true;
                        }
                    } else if line.starts_with("Writeback:") {
                        if let Some(val) = line.split_whitespace().nth(1).and_then(|s| s.parse::<u64>().ok()) {
                            writeback_kb = val;
                            found = true;
                        }
                    }
                }
                if found {
                    mem_dirty_bytes = Some((dirty_kb + writeback_kb) * 1024);
                }
            }
        }

        SystemSensorsSnapshot {
            cpu_brand,
            cpu_cores_physical,
            cpu_cores_logical,
            cpu_global_usage: cpu_global_usage.unwrap_or(0.0),
            cpu_usage_available: cpu_global_usage.is_some(),
            cpu_core_usages,
            cpu_frequency_mhz,
            cpu_frequencies_mhz,
            cpu_power_watts,
            cpu_power_cap_watts,
            cpu_temp,
            cpu_tjunction_max,
            mem_total_bytes,
            mem_used_bytes,
            mem_free_bytes,
            mem_available_bytes,
            mem_dirty_bytes,
            mem_usage_pct,
            swap_total_bytes,
            swap_used_bytes,
            swap_usage_pct,
            ram_temp,
            memory_hw,
            gpus,
            displays,
            power,
            disks,
            physical_disks,
            storage_temp,
            total_disk_read_rate_bps,
            total_disk_write_rate_bps,
            total_disk_rates_available,
            networks,
            network_stats_available,
            network_rates_available,
            total_rx_rate_bps,
            total_tx_rate_bps,
            total_rx_bytes,
            total_tx_bytes,
            temp_sensors,
            fan_sensors,
            process_count: include_top_apps.then_some(top_apps.len()),
            top_apps,
            processes_collected: include_top_apps,
            process_network_collected: include_top_apps && include_process_network,
            process_network_supported: cfg!(target_os = "linux"),
            network_details_collected: false,
            os_name: System::name().unwrap_or_default(),
            os_version: System::os_version().unwrap_or_default(),
            uptime_secs,
            socket_total,
            socket_tcp,
            socket_udp,
            socket_stats_available,
            active_sockets: Vec::new(),
            active_sockets_available: false,
            hardware_access_unlocked: false,
            hardware_access_error: None,
            hardware_access_sampled_at: None,
            timestamp: Some(now),
        }
    }
}

include!("../../shared/sensors/disk_inventory.rs");

include!("../../shared/sensors/network.rs");

include!("../../shared/sensors/disk_stats.rs");

include!("../../shared/sensors/hwmon.rs");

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

pub fn query_remote_sensors(host: &SshRemoteHost, include_processes: bool, include_process_network: bool, include_network_details: bool, include_gpu_engines: bool, include_ram_modules: bool, include_network_rates: bool, include_cpu_cores: bool, include_disk_rates: bool, include_thermals: bool) -> Result<SystemSensorsSnapshot, String> {
    let script = remote_linux_sensor_script!(
        r#"not (name.startswith("package") or name.startswith("cpu package"))"#
    );

    let host_key = remote_sensor_host_key(host);
    let known_windows = known_windows_remote_hosts().lock().unwrap().contains(&host_key);
    let parsed = if known_windows {
        match query_remote_windows_sensors(host, include_processes, include_network_details, include_gpu_engines, include_ram_modules, include_network_rates, include_cpu_cores, include_disk_rates, include_thermals)? {
            Some(data) => data,
            None => {
                known_windows_remote_hosts().lock().unwrap().remove(&host_key);
                return Err("Remote host no longer reports Windows through PowerShell".to_string());
            }
        }
    } else {
        let command = remote_sensor_command(
            include_processes,
            include_process_network,
            include_network_details,
        );
        let out = run_remote_sensor_script(host, &command, script)?;
        let python_failure = format!("{} {}", String::from_utf8_lossy(&out.stderr).trim(), String::from_utf8_lossy(&out.stdout).trim());
        let mut python_error = if out.status.success() { None } else {
            Some(format!("Remote sensor query failed: {}", python_failure.trim()))
        };
        let python_data: serde_json::Value = if let Some(error) = &python_error {
            serde_json::json!({ "error": error })
        } else {
            match serde_json::from_slice(&out.stdout) {
                Ok(data) => data,
                Err(_error) if remote_python_is_missing(&python_failure) => {
                    python_error = Some(format!("Remote Python sensor collector unavailable: {}", python_failure.trim()));
                    serde_json::json!({ "error": python_error })
                }
                Err(error) => return Err(format!("Failed to parse remote sensor json: {}", error)),
            }
        };
        let windows_host = python_error.as_deref().is_some_and(remote_python_is_missing)
            || python_data["error"].as_str().is_some_and(|error| error.contains("detected Windows"));
        if python_error.is_some() && !windows_host {
            return Err(python_error.unwrap());
        }
        if windows_host {
            match query_remote_windows_sensors(host, include_processes, include_network_details, include_gpu_engines, include_ram_modules, include_network_rates, include_cpu_cores, include_disk_rates, include_thermals) {
                Ok(Some(windows_data)) => {
                    known_windows_remote_hosts().lock().unwrap().insert(host_key);
                    windows_data
                }
                Ok(None) => return Err(python_error.unwrap_or_else(|| python_data["error"].as_str().unwrap_or("Remote Windows sensor collection is unavailable").to_string())),
                Err(error) => return Err(if let Some(python_error) = python_error { format!("{python_error}; Windows collector: {error}") } else { error }),
            }
        } else {
            python_data
        }
    };
    if let Some(error) = parsed["error"].as_str() { return Err(error.to_string()); }

    let cpu_brand = parsed["cpu_model"].as_str().unwrap_or("Remote CPU").to_string();
    let cpu_cores = parsed["cores"].as_u64()
        .and_then(|value| usize::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| "Remote sensor data has no valid logical CPU count".to_string())?;
    let cpu_usage = parse_cpu_usage(&parsed["cpu_usage"]);
    let cpu_global_usage = cpu_usage.unwrap_or(0.0);
    let cpu_core_usages = parse_cpu_core_usages(&parsed["cpu_core_usages"]);

    let mut cpu_frequencies_mhz = Vec::new();
    if let Some(arr) = parsed["cpu_freqs"].as_array() {
        for f in arr {
            if let Some(val) = f.as_u64() {
                cpu_frequencies_mhz.push(val);
            }
        }
    }
    let cpu_frequency_mhz = average_cpu_frequency(&cpu_frequencies_mhz);

    let cpu_power_cap_watts = parsed["cpu_power_cap"].as_f64()
        .filter(|value| value.is_finite() && (0.0..=f32::MAX as f64).contains(value)).map(|value| value as f32);
    let cpu_power_watts = parsed["cpu_power"].as_f64().map(|v| v as f32)
        .filter(|value| value.is_finite() && *value >= 0.0);

    let mem_total_bytes = parsed["mem_total"].as_u64().filter(|total| *total > 0)
        .ok_or_else(|| "Remote sensor data has no valid total memory reading".to_string())?;
    let mem_avail = parsed["mem_avail"].as_u64().filter(|available| *available <= mem_total_bytes)
        .ok_or_else(|| "Remote sensor data has no valid available memory reading".to_string())?;
    let mem_used_bytes = mem_total_bytes.saturating_sub(mem_avail);
    let mem_usage_pct = if mem_total_bytes > 0 {
        (mem_used_bytes as f32 / mem_total_bytes as f32) * 100.0
    } else {
        0.0
    };

    let swap_total_bytes = parsed["swap_total"].as_u64()
        .ok_or_else(|| "Remote sensor data has no valid total swap reading".to_string())?;
    let swap_free = parsed["swap_free"].as_u64().filter(|free| *free <= swap_total_bytes)
        .ok_or_else(|| "Remote sensor data has no valid available swap reading".to_string())?;
    let swap_used_bytes = swap_total_bytes.saturating_sub(swap_free);
    let swap_usage_pct = if swap_total_bytes > 0 {
        (swap_used_bytes as f32 / swap_total_bytes as f32) * 100.0
    } else {
        0.0
    };

    let total_disk_read = parsed["total_disk_read_rate"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
    let total_disk_write = parsed["total_disk_write_rate"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
    let total_disk_rates_available = total_disk_read.is_some() && total_disk_write.is_some();
    let total_disk_read_rate_bps = total_disk_read.unwrap_or(0.0);
    let total_disk_write_rate_bps = total_disk_write.unwrap_or(0.0);

    let mut disks = Vec::new();
    if let Some(arr) = parsed["disks"].as_array() {
        for d in arr {
            let (Some(name), Some(mount_point), Some(total), Some(used), Some(avail)) = (
                d["name"].as_str(), d["mount"].as_str(), d["total"].as_u64(),
                d["used"].as_u64(), d["avail"].as_u64(),
            ) else { continue; };
            if name.is_empty() || mount_point.is_empty() || total == 0 || used > total || avail > total { continue; }
            let pct = (used as f32 / total as f32) * 100.0;
            let r_rate = d["read_rate"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
            let w_rate = d["write_rate"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
            let disk_rates_available = r_rate.is_some() && w_rate.is_some();
            let r_total = d["total_read"].as_u64().unwrap_or(0);
            let w_total = d["total_write"].as_u64().unwrap_or(0);

            disks.push(DiskInfo {
                name: name.to_string(),
                mount_point: mount_point.to_string(),
                fs_type: String::new(),
                total_bytes: total,
                available_bytes: avail,
                used_bytes: used,
                usage_pct: pct,
                read_rate_bps: r_rate.unwrap_or(0.0),
                write_rate_bps: w_rate.unwrap_or(0.0),
                disk_rates_available,
                total_read_bytes: r_total,
                total_write_bytes: w_total,
            });
        }
    }

    let mut gpus = Vec::new();
    if let Some(arr) = parsed["gpus"].as_array() {
        for g in arr {
            let mem_used_mb = g["mem_used"].as_u64();
            let mem_total_mb = g["mem_total"].as_u64();
            let memory = match (mem_used_mb, mem_total_mb) {
                (Some(used), Some(total)) if used > total => (None, None),
                values => values,
            };
            gpus.push(GpuSensorInfo { device_path: g["device_path"].as_str().unwrap_or("").to_string(), engine_loads: Vec::new(),
                name: g["name"].as_str().filter(|name| !name.trim().is_empty()).unwrap_or("Unknown GPU").to_string(),
                load_pct: g["load"].as_f64().filter(|v| v.is_finite() && (0.0..=100.0).contains(v)).map(|v| v as f32),
                temp: parse_reported_temperature(&g["temp"]),
                mem_used_mb: memory.0,
                mem_total_mb: memory.1,
                clock_mhz: g["clock_mhz"].as_u64().and_then(|v| u32::try_from(v).ok()),
                mem_clock_mhz: g["mem_clock_mhz"].as_u64().and_then(|v| u32::try_from(v).ok()),
                power_watts: g["power_watts"].as_f64().filter(|v| v.is_finite() && (0.0..=f32::MAX as f64).contains(v)).map(|v| v as f32),
                power_limit_watts: g["power_limit_watts"].as_f64().filter(|v| v.is_finite() && (0.0..=f32::MAX as f64).contains(v)).map(|v| v as f32),
                driver: g["driver"].as_str().unwrap_or("").to_string(),
            });
        }
    }

    if parsed["gpu_engines"].is_array() { apply_windows_gpu_engine_counters(&mut gpus, &parsed["gpu_engines"]); }

    let mut batteries = Vec::new();
    let mut ac_online = None;
    if let Some(p_obj) = parsed.get("power") {
        ac_online = p_obj["ac_online"].as_bool();
        if let Some(b_arr) = p_obj["batteries"].as_array() {
            for b in b_arr {
                let value = |key: &str| b[key].as_f64()
                    .filter(|value| value.is_finite() && *value >= 0.0 && *value <= f32::MAX as f64)
                    .map(|value| value as f32);
                batteries.push(BatteryInfo {
                    device_id: b["device_id"].as_str().filter(|id| !id.trim().is_empty())
                        .or_else(|| b["name"].as_str().filter(|name| !name.trim().is_empty()))
                        .unwrap_or("Unknown battery").to_string(),
                    name: b["name"].as_str().filter(|name| !name.trim().is_empty()).unwrap_or("Unknown battery").to_string(),
                    present: true,
                    status: b["status"].as_str().unwrap_or("Unknown").to_string(),
                    capacity_pct: parse_battery_percentage(&b["capacity_pct"]),
                    power_watts: value("power_watts"),
                    voltage_volts: value("voltage_volts"),
                    energy_wh: value("energy_wh"),
                    energy_full_wh: value("energy_full_wh"),
                    energy_design_wh: value("energy_design_wh"),
                    energy_estimated: b["energy_estimated"].as_bool().unwrap_or(false),
                    health_pct: parse_battery_percentage(&b["health_pct"]),
                    cycle_count: b["cycle_count"].as_u64().and_then(|value| u32::try_from(value).ok()),
                    technology: b["technology"].as_str().unwrap_or("").to_string(),
                    model_name: b["model_name"].as_str().unwrap_or("").to_string(),
                    manufacturer: b["manufacturer"].as_str().unwrap_or("").to_string(),
                });
            }
        }
    }

    let total_battery_pct = reported_battery_charge(&batteries);

    let total_power_watts = if batteries.is_empty() { None } else {
        batteries.iter().map(|battery| battery.power_watts).sum::<Option<f32>>().filter(|watts| watts.is_finite())
    };

    let charge_limit = parsed.get("power").and_then(|p| p.get("charge_limit")).and_then(|v| v.as_u64())
        .and_then(|value| u32::try_from(value).ok()).filter(|value| (1..=100).contains(value));
    let power = PowerSupplyInfo {
        ac_online,
        batteries,
        total_battery_pct,
        total_power_watts,
        backlight_ratio: None,
        usb_power_watts: None,
        kbd_lights_watts: None,
        charge_limit,
    };

    let mut temp_sensors = Vec::new();
    let mut cpu_temp = None;
    let mut ram_temp = None;
    let mut storage_temp = None;
    let mut gpu_temps = Vec::new();

    if let Some(arr) = parsed["temps"].as_array() {
        for t in arr {
            let chip = t["chip"].as_str().unwrap_or("").to_string();
            let label = t["label"].as_str().unwrap_or("").to_string();
            let Some(temp) = parse_reported_temperature(&t["temp"]) else { continue; };
            let cat = categorize_sensor(&label, &chip);

            match cat {
                SensorCategory::Cpu => cpu_temp = hottest_temperature(cpu_temp, temp),
                SensorCategory::Memory => ram_temp = hottest_temperature(ram_temp, temp),
                SensorCategory::Storage => storage_temp = hottest_temperature(storage_temp, temp),
                SensorCategory::Gpu => gpu_temps.push(temp),
                _ => {}
            }

            let crit = parse_reported_temperature(&t["crit"]);
            let max = parse_reported_temperature(&t["max"]);

            temp_sensors.push(TempSensor {
                name: label,
                chip,
                temp,
                max,
                crit,
                category: cat,
            });
        }
    }
    apply_unambiguous_gpu_temperature(&mut gpus, &gpu_temps);

    let fan_sensors = parse_remote_fan_sensors(&parsed["fans"]);
    let (networks, network_stats_available, network_rates_available) = parse_remote_network_rows(&parsed)?;

    let (total_rx_bytes, total_tx_bytes, total_rx_rate_bps, total_tx_rate_bps) = network_totals(&networks);

    let top_apps = parse_remote_process_rows(&parsed, include_processes)?;
    let active_socket_rows = parse_active_sockets(&parsed["active_sockets"]);
    let active_sockets_available = active_socket_rows.is_some();
    let active_sockets = active_socket_rows.unwrap_or_default();

    let uptime_secs = parsed["uptime"].as_u64().unwrap_or(0);
    let socket_counts = parsed["socket_stats"].as_array().filter(|values| values.len() == 3).and_then(|values| {
        Some((
            usize::try_from(values[0].as_u64()?).ok()?,
            usize::try_from(values[1].as_u64()?).ok()?,
            usize::try_from(values[2].as_u64()?).ok()?,
        ))
    });
    let (socket_total, socket_tcp, socket_udp, socket_stats_available) = match socket_counts {
        Some((total, tcp, udp)) => (total.max(tcp.saturating_add(udp)), tcp, udp, true),
        None => (0, 0, 0, false),
    };
    let mut physical_disks = Vec::new();
    if let Some(arr) = parsed["physical_disks"].as_array() {
        for p in arr {
            let Some(name) = p["name"].as_str().filter(|name| !name.trim().is_empty()) else {
                continue;
            };
            let Some(total_bytes) = p["total_bytes"].as_u64().filter(|size| *size > 0) else {
                continue;
            };
            let is_ssd = p["is_ssd"].as_bool();
            let name = name.to_string();
            let model = p["model"]
                .as_str()
                .filter(|model| !model.trim().is_empty())
                .unwrap_or("Unknown disk")
                .to_string();
            let bus_interface = p["bus_interface"].as_str().unwrap_or("").to_string();
            let smart_status = p["smart_status"].as_str().unwrap_or("").to_string();
            let discard_supported = p["discard_supported"].as_bool();
            let mut partitions = Vec::new();
            if let Some(parts) = p["partitions"].as_array() {
                for part in parts {
                    let Some(part_name) = part["name"].as_str().filter(|name| !name.trim().is_empty()) else {
                        continue;
                    };
                    let Some(size_bytes) = part["size_bytes"].as_u64().filter(|size| *size > 0) else {
                        continue;
                    };
                    let Some(partition_num) = part["partition_num"]
                        .as_u64()
                        .and_then(|number| u32::try_from(number).ok())
                        .filter(|number| *number > 0)
                    else {
                        continue;
                    };
                    partitions.push(DiskPartitionInfo {
                        name: part_name.to_string(),
                        size_bytes,
                        partition_num,
                    });
                }
            }
            let partition_count = p["partition_count"].as_u64().and_then(|count| usize::try_from(count).ok());
            let read_rate = p["read_rate"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
            let write_rate = p["write_rate"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
            physical_disks.push(PhysicalDiskInfo {
                name,
                model,
                bus_interface,
                smart_status,
                discard_supported,
                total_bytes,
                is_ssd,
                partition_count,
                partitions,
                read_rate_bps: read_rate.unwrap_or(0.0),
                write_rate_bps: write_rate.unwrap_or(0.0),
                disk_rates_available: read_rate.is_some() && write_rate.is_some(),
            });
        }
    }

    let cpu_tjunction_max = detect_hardware_cpu_tjunction_max(&temp_sensors);

    Ok(SystemSensorsSnapshot {
        cpu_brand,
        cpu_cores_physical: parsed["physical_cores"].as_u64().and_then(|value| usize::try_from(value).ok()).unwrap_or(0),
        cpu_cores_logical: cpu_cores,
        cpu_global_usage,
        cpu_usage_available: cpu_usage.is_some(),
        cpu_core_usages,
        cpu_frequency_mhz,
        cpu_frequencies_mhz,
        cpu_power_watts,
        cpu_power_cap_watts,
        cpu_temp,
        cpu_tjunction_max,
        mem_total_bytes,
        mem_used_bytes,
        mem_free_bytes: parsed["mem_free"].as_u64(),
        mem_available_bytes: mem_avail,
        mem_dirty_bytes: None,
        mem_usage_pct,
        swap_total_bytes,
        swap_used_bytes,
        swap_usage_pct,
        ram_temp,
        memory_hw: parse_remote_windows_memory_modules(&parsed["memory_modules"]),
        gpus,
        displays: parse_windows_displays(&parsed["gpus"]),
        power,
        disks,
        physical_disks,
        storage_temp,
        total_disk_read_rate_bps,
        total_disk_write_rate_bps,
        total_disk_rates_available,
        networks,
        network_stats_available,
        network_rates_available,
        total_rx_rate_bps,
        total_tx_rate_bps,
        total_rx_bytes,
        total_tx_bytes,
        temp_sensors,
        fan_sensors,
        process_count: parsed["process_count"].as_u64().and_then(|value| usize::try_from(value).ok()),
        top_apps,
        processes_collected: parsed["processes_collected"].as_bool().unwrap_or(include_processes),
        process_network_collected: parsed["process_network_collected"].as_bool().unwrap_or(include_processes && include_process_network),
        process_network_supported: parsed["process_network_supported"].as_bool()
            .unwrap_or(parsed["os_name"].as_str().is_some_and(|name| name.to_ascii_lowercase().contains("linux"))),
        network_details_collected: parsed["network_details_collected"].as_bool().unwrap_or(include_network_details),
        os_name: parsed["os_name"].as_str().unwrap_or("").to_string(),
        os_version: parsed["os_version"].as_str().unwrap_or("").to_string(),
        uptime_secs,
        socket_total,
        socket_tcp,
        socket_udp,
        socket_stats_available,
        active_sockets,
        active_sockets_available,
        hardware_access_unlocked: false,
        hardware_access_error: None,
        hardware_access_sampled_at: None,
        timestamp: Some(Instant::now()),
    })
}

#[cfg(test)]
mod tests {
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
