pub fn query_remote_sensors(
    host: &SshRemoteHost,
    include_processes: bool,
    include_process_network: bool,
    include_network_details: bool,
    include_gpu_engines: bool,
    include_ram_modules: bool,
    include_network_rates: bool,
    include_cpu_cores: bool,
    include_disk_rates: bool,
    include_thermals: bool,
) -> Result<SystemSensorsSnapshot, String> {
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
        let out = run_remote_sensor_script(host, &command, LINUX_SENSOR_SCRIPT)?;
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
                SensorCategory::Cpu => cpu_temp = select_cpu_temperature(cpu_temp, &label, temp),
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
        timestamp: Some(Instant::now()),
        ..Default::default()
    })
}
