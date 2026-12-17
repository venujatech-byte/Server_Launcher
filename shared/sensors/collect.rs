impl SystemSensorsCollector {
    pub fn collect_with_top_apps(
        &mut self,
        include_top_apps: bool,
        include_process_network: bool,
    ) -> SystemSensorsSnapshot {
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
                SensorCategory::Cpu => cpu_temp = select_cpu_temperature(cpu_temp, &s.name, s.temp),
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
            timestamp: Some(now),
            ..Default::default()
        }
    }
}
