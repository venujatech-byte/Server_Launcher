/// Reads Android hardware and resource sensor data in one device shell session.
pub fn query_device_sensors(serial: &str) -> Result<AdbDeviceSensors, String> {
    let script = r#"
echo __CPUINFO__; cat /proc/cpuinfo
echo __CPU_STAT__; cat /proc/stat
echo __CPU_FREQ__; for freq in /sys/devices/system/cpu/cpu[0-9]*/cpufreq/scaling_cur_freq; do [ -r "$freq" ] && cat "$freq"; done
echo __MEMINFO__; cat /proc/meminfo
echo __TOP__; top -b -n 1 -m 120
echo __PROCESS_UID__; ps -A -o UID,PID
echo __PROC_IO__; su -c 'top -b -n 1 -m 120 | while read -r pid rest; do case "$pid" in ""|*[!0-9]*) continue;; esac; r=0; w=0; while read -r key value; do case "$key" in read_bytes:) r=$value;; write_bytes:) w=$value;; esac; done 2>/dev/null < "/proc/$pid/io"; echo "$pid $r $w"; done' 2>/dev/null
echo __GPU_MEM__; su -c 'gpu_proc=/sys/kernel/debug/kgsl/proc; [ -d "$gpu_proc" ] || gpu_proc=/d/kgsl/proc; [ -d "$gpu_proc" ] || exit 0; echo AVAILABLE; for d in "$gpu_proc"/*; do [ -r "$d/mem" ] || continue; echo "GPU_PID ${d##*/}"; cat "$d/mem"; done' 2>/dev/null
echo __NET_UID__; dumpsys netstats detail 2>/dev/null | awk '/ident=.*uid=/ {uid=""; for(i=1;i<=NF;i++) if($i ~ /^uid=/) {split($i,a,"="); uid=a[2]}} /st=.*rb=.*tb=/ && uid ~ /^[0-9]+$/ {rb=0;tb=0;for(i=1;i<=NF;i++){if($i~/^rb=/){split($i,a,"=");rb=a[2]} if($i~/^tb=/){split($i,a,"=");tb=a[2]}} total[uid]+=rb+tb} END {for(uid in total) print uid,total[uid]}'
echo __BATTERY__; dumpsys battery; cat /sys/class/power_supply/battery/uevent 2>/dev/null; su -c cat /sys/class/power_supply/battery/uevent 2>/dev/null
battery_stats=$(dumpsys batterystats --charged 2>/dev/null)
echo __BATTERYSTATS__; printf '%s\n' "$battery_stats" | sed -n '/Estimated power use/,/^$/p'
echo __BATTERYSTATS_TIME__; printf '%s\n' "$battery_stats" | grep -m1 -E 'Time on battery:'
echo __GOVERNOR__; cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null; cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_available_governors 2>/dev/null
echo __NETDEV__; cat /proc/net/dev
echo __DISKSTATS__; cat /proc/diskstats
echo __DF__; df -k /data 2>/dev/null; df -k /storage/emulated/0 2>/dev/null; df -k /sdcard 2>/dev/null
echo __THERMAL_ZONES__; for zone in /sys/class/thermal/thermal_zone*; do if [ -r "$zone/temp" ]; then printf '%s ' "$(cat "$zone/type" 2>/dev/null)"; cat "$zone/temp"; fi; done
echo __WIFI__; settings get global wifi_on
echo __BLUETOOTH__; settings get global bluetooth_on; dumpsys bluetooth_manager 2>/dev/null | sed -n '1,/^AdapterState:/p'; dumpsys bluetooth_manager 2>/dev/null | grep -E -m 20 '(Profile: |  mActiveDevice:)'
echo __GPU__; getprop ro.hardware.egl; getprop ro.board.platform
echo __SOCKSTAT__; cat /proc/net/sockstat
echo __UPTIME__; cat /proc/uptime
echo __TELEPHONY__; getprop gsm.operator.alpha; getprop gsm.sim.operator.alpha; getprop gsm.sim.state; getprop gsm.network.type; getprop gsm.operator.numeric; getprop gsm.operator.iso-country; getprop gsm.version.baseband; getprop gsm.version.ril-impl; settings get global mobile_data 2>/dev/null; settings get global data_roaming 2>/dev/null
"#;
    let output = adb_cmd(Some(serial), &["shell", script])?;
    let mut sections = HashMap::new();
    let mut current = "";
    for line in output.lines() {
        if let Some(name) = line.strip_prefix("__").and_then(|line| line.strip_suffix("__")) {
            current = name;
            sections.entry(current).or_insert_with(String::new);
        } else if !current.is_empty() {
            let section: &mut String = sections.get_mut(current).expect("section was inserted");
            section.push_str(line);
            section.push('\n');
        }
    }
    let section = |name: &str| sections.get(name).map(String::as_str).unwrap_or("");

    let mem_value = |name: &str| {
        section("MEMINFO")
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}:")))
            .and_then(|value| value.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok())
    };
    let cpu_lines: Vec<&str> = section("CPUINFO").lines().collect();
    let cpu_model = ["Hardware", "model name", "Processor"]
        .iter()
        .find_map(|key| {
            cpu_lines.iter().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim().eq_ignore_ascii_case(key).then_some(value.trim())
            })
        })
        .unwrap_or("")
        .to_string();
    let cpu_cores = cpu_lines
        .iter()
        .filter(|line| line.trim_start().starts_with("processor"))
        .count();
    let cpu_counters = section("CPU_STAT")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.next()?;
            if !name.starts_with("cpu") {
                return None;
            }
            let values: Vec<u64> = fields.filter_map(|field| field.parse().ok()).collect();
            let idle = *values.get(3)? + values.get(4).copied().unwrap_or(0);
            Some(AdbCpuCounters {
                name: name.to_string(),
                total: values.iter().sum(),
                idle,
            })
        })
        .collect();
    let cpu_frequencies_mhz = section("CPU_FREQ")
        .lines()
        .filter_map(|line| line.trim().parse::<u64>().ok())
        .map(|khz| khz / 1000)
        .collect();

    let uid_by_pid: HashMap<u32, u32> = section("PROCESS_UID")
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
        })
        .collect();
    let network_by_uid: HashMap<u32, u64> = section("NET_UID")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
        })
        .collect();
    let disk_counters_by_pid: HashMap<u32, (u64, u64)> = section("PROC_IO")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?.parse().ok()?, (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?)))
        })
        .collect();
    let disk_rates_by_pid = process_disk_rates(serial, &disk_counters_by_pid);
    let gpu_section = section("GPU_MEM");
    let gpu_data_available = gpu_section.lines().any(|line| line.trim() == "AVAILABLE");
    let mut gpu_memory_by_pid = HashMap::<u32, u64>::new();
    let mut gpu_pid = None;
    for line in gpu_section.lines() {
        let line = line.trim();
        if let Some(pid) = line.strip_prefix("GPU_PID ").and_then(|pid| pid.parse::<u32>().ok()) {
            gpu_pid = Some(pid);
        } else if let (Some(pid), Some(bytes)) = (gpu_pid, line.split_whitespace().nth(2).and_then(|value| value.parse::<u64>().ok())) {
            *gpu_memory_by_pid.entry(pid).or_default() += bytes;
        }
    }

    let top_processes = section("TOP")
        .lines()
        .filter_map(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            let pid = columns.first()?.parse::<u32>().ok()?;
            if columns.len() < 9 {
                return None;
            }
            let cpu_pct = columns[8]
                .trim_end_matches('%')
                .parse::<f32>()
                .ok()
                .map(|p| (p * 10.0).round() / 10.0);
            Some(AdbSensorProcess {
                pid,
                uid: uid_by_pid.get(&pid).copied(),
                name: columns.get(11..).unwrap_or(&[]).join(" ").trim().to_string(),
                cpu_pct,
                memory: columns.get(5).copied().unwrap_or("").to_string(),
                memory_kb: columns
                    .get(5)
                    .and_then(|value| parse_top_memory_kb(value)),
                disk_rate_bps: disk_rates_by_pid.get(&pid).copied(),
                network_bytes: uid_by_pid.get(&pid).and_then(|uid| network_by_uid.get(uid)).copied(),
                gpu_memory_bytes: gpu_data_available.then(|| gpu_memory_by_pid.get(&pid).copied().unwrap_or(0)),
            })
        })
        .filter(|process| !process.name.is_empty() && !process.name.starts_with("top ") && !process.name.starts_with("sh "))
        .take(150)
        .collect();
    let cpu_usage_pct = section("TOP")
        .lines()
        .find(|line| line.to_ascii_lowercase().contains("%cpu"))
        .and_then(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            let total = columns.first()?.trim_end_matches("%cpu").parse::<f32>().ok()?;
            let idle = columns.iter().find_map(|part| {
                part.strip_suffix("%idle")?.parse::<f32>().ok()
            })?;
            (total > 0.0).then_some((((total - idle) / total * 100.0).clamp(0.0, 100.0) * 10.0).round() / 10.0)
        });

    let network_interfaces = section("NETDEV")
        .lines()
        .skip(2)
        .filter_map(|line| {
            let (name, counters) = line.split_once(':')?;
            let counters: Vec<&str> = counters.split_whitespace().collect();
            Some(AdbNetworkInterface {
                name: name.trim().to_string(),
                rx_bytes: counters.first()?.parse().ok()?,
                tx_bytes: counters.get(8)?.parse().ok()?,
            })
        })
        .collect();

    let disk_counters = section("DISKSTATS")
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let name = *fields.get(2)?;
            Some(AdbDiskCounters {
                name: name.to_string(),
                read_sectors: fields.get(5)?.parse().ok()?,
                written_sectors: fields.get(9)?.parse().ok()?,
            })
        })
        .collect();
    let mut storage_internal = None;
    let mut storage_shared = None;
    for line in section("DF").lines() {
        let Some((mount, total, free)) = parse_android_df_line(line) else { continue; };
        if mount.starts_with("/data") && storage_internal.is_none() {
            storage_internal = Some((total, free));
        } else if mount.starts_with("/storage/emulated") && storage_shared.is_none() {
            storage_shared = Some((total, free));
        }
    }

    let temperatures = section("THERMAL_ZONES").lines().filter_map(|line| {
        let (name, value) = line.rsplit_once(char::is_whitespace)?;
        let mut temp_c = value.trim().parse::<f32>().ok()?;
        if temp_c.abs() > 200.0 {
            temp_c /= 1000.0;
        }
        temp_c = (temp_c * 10.0).round() / 10.0;
        Some(AdbTemperatureSensor {
            name: if name.trim().is_empty() { "Thermal zone" } else { name.trim() }.to_string(),
            temp_c,
        })
    }).collect();

    let parse_toggle = |name: &str| {
        let raw = section(name).trim();
        match raw {
            "1" => Some(true),
            "0" => Some(false),
            _ if raw.lines().any(|line| line.trim() == "enabled: true" || line.trim() == "state: ON") => Some(true),
            _ if raw.lines().any(|line| line.trim() == "enabled: false" || line.trim() == "state: OFF") => Some(false),
            _ => None,
        }
    };
    let battery_uevent_val = |key: &str| {
        section("BATTERY")
            .lines()
            .find_map(|line| line.trim().strip_prefix(&format!("POWER_SUPPLY_{key}=")))
            .map(str::trim)
    };
    let battery_value = |prefix: &str| {
        section("BATTERY")
            .lines()
            .find_map(|line| line.trim().strip_prefix(prefix))
            .map(str::trim)
    };
    let gpu: Vec<&str> = section("GPU").lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let battery_plugged = ["AC", "USB", "Wireless"]
        .iter()
        .find(|source| battery_value(&format!("{source} powered:")) == Some("true"))
        .map(|source| source.to_string())
        .unwrap_or_else(|| "Not charging".to_string());
    let uptime_secs = section("UPTIME")
        .split_whitespace()
        .next()
        .and_then(|value| value.parse::<f64>().ok())
        .map(|seconds| seconds as u64);
    let battery_status = battery_value("status:")
        .and_then(|status| match status {
            "2" => Some("Charging"),
            "3" => Some("Discharging"),
            "4" => Some("Not charging"),
            "5" => Some("Full"),
            _ => None,
        })
        .or_else(|| battery_uevent_val("STATUS").map(|s| match s {
            "Charging" => "Charging",
            "Discharging" => "Discharging",
            "Not charging" => "Not charging",
            "Full" => "Full",
            other => other,
        }))
        .unwrap_or("Unavailable")
        .to_string();

    let battery_current_ua = battery_uevent_val("CURRENT_NOW")
        .and_then(|val| val.parse::<i64>().ok())
        .or_else(|| {
            battery_value("current now:")
                .and_then(|val| val.parse::<i64>().ok())
        });
    let battery_charge_counter_uah = battery_uevent_val("CHARGE_COUNTER")
        .and_then(|val| val.parse::<u64>().ok())
        .or_else(|| {
            battery_value("Charge counter:")
                .or_else(|| battery_value("charge counter:"))
                .and_then(|val| val.parse::<u64>().ok())
        });
    let battery_charge_full_uah = battery_uevent_val("CHARGE_FULL")
        .and_then(|val| val.parse::<u64>().ok());
    let battery_charge_full_design_uah = battery_uevent_val("CHARGE_FULL_DESIGN")
        .and_then(|val| val.parse::<u64>().ok());
    let battery_cycle_count = battery_uevent_val("BATTERY_CYCLE")
        .and_then(|val| val.parse::<u64>().ok())
        .or_else(|| {
            battery_value("mSavedBatteryUsage:")
                .and_then(|val| val.parse::<u64>().ok())
                .map(|usage| usage / 100)
        })
        .or_else(|| battery_uevent_val("CYCLE_COUNT").and_then(|val| val.parse::<u64>().ok()));
    let battery_technology = battery_uevent_val("TECHNOLOGY")
        .map(str::to_string)
        .or_else(|| battery_value("technology:").map(str::to_string))
        .or_else(|| Some("Li-ion".to_string()));

    let power_attribution = parse_power_attribution(section("BATTERYSTATS"));

    let power_attribution_secs = parse_battery_time(section("BATTERYSTATS_TIME"));

    let governor_lines: Vec<&str> = section("GOVERNOR").lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let cpu_governor = governor_lines.first().map(|s| s.to_string());
    let cpu_available_governors = governor_lines
        .get(1)
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();

    let battery_health_raw = battery_uevent_val("HEALTH")
        .or_else(|| battery_value("health:"))
        .unwrap_or("");
    let battery_health = match battery_health_raw {
        "2" | "Good" | "good" => "Good",
        "3" | "Overheat" | "overheat" => "Overheat",
        "4" | "Dead" | "dead" => "Dead",
        "5" | "Over voltage" | "over_voltage" => "Over Voltage",
        "6" | "Unspecified failure" => "Failure",
        "7" | "Cold" | "cold" => "Cold",
        other if !other.is_empty() => other,
        _ => "Good",
    }.to_string();

    let mut socket_total = 0;
    let mut socket_tcp = 0;
    let mut socket_udp = 0;
    for line in section("SOCKSTAT").lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if line.starts_with("sockets:") {
            if parts.len() >= 3 {
                socket_total = parts[2].parse().unwrap_or(0);
            }
        } else if line.starts_with("TCP:") {
            for (i, &p) in parts.iter().enumerate() {
                if p == "inuse" || p == "alloc" {
                    if let Some(&val) = parts.get(i + 1) {
                        socket_tcp = val.parse().unwrap_or(socket_tcp);
                    }
                }
            }
        } else if line.starts_with("UDP:") {
            for (i, &p) in parts.iter().enumerate() {
                if p == "inuse" {
                    if let Some(&val) = parts.get(i + 1) {
                        socket_udp = val.parse().unwrap_or(socket_udp);
                    }
                }
            }
        }
    }

    let bt_section = section("BLUETOOTH");
    let mut bt_name = None;
    let mut bt_address = None;
    let mut bt_state = None;
    let mut bt_scan_mode = None;
    let mut bt_conn_state = None;
    let mut bt_class = None;
    let mut bt_uptime = None;
    let mut bt_max_audio = None;
    let mut bt_a2dp_offload = None;
    let mut bt_active_dev = None;
    let mut bt_profiles = Vec::new();
    let mut bt_bonded = Vec::new();
    let mut in_bonded = false;

    for line in bt_section.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if in_bonded { in_bonded = false; }
            continue;
        }

        if trimmed.starts_with("mSnoopLog") || trimmed.starts_with("AdapterState:") {
            in_bonded = false;
        }

        if in_bonded {
            if trimmed.contains(':') && trimmed.len() >= 17 {
                bt_bonded.push(trimmed.to_string());
            }
        }

        if trimmed == "Bonded devices:" {
            in_bonded = true;
            continue;
        }

        if let Some(val) = trimmed.strip_prefix("name: ").or_else(|| trimmed.strip_prefix("Name: ")) {
            if bt_name.is_none() && !val.is_empty() && val != "null" {
                bt_name = Some(val.to_string());
            }
        } else if let Some(val) = trimmed.strip_prefix("address: ").or_else(|| trimmed.strip_prefix("Address: ")) {
            if bt_address.is_none() && !val.is_empty() && val != "null" {
                bt_address = Some(val.to_string());
            }
        } else if let Some(val) = trimmed.strip_prefix("state: ").or_else(|| trimmed.strip_prefix("State: ")) {
            if bt_state.is_none() && !val.is_empty() {
                bt_state = Some(val.to_string());
            }
        } else if let Some(val) = trimmed.strip_prefix("ScanMode: ") {
            bt_scan_mode = Some(val.to_string());
        } else if let Some(val) = trimmed.strip_prefix("ConnectionState: ") {
            bt_conn_state = Some(val.to_string());
        } else if let Some(val) = trimmed.strip_prefix("BluetoothClass: ") {
            bt_class = Some(val.to_string());
        } else if let Some(val) = trimmed.strip_prefix("time since enabled: ") {
            bt_uptime = Some(val.to_string());
        } else if let Some(val) = trimmed.strip_prefix("MaxConnectedAudioDevices: ") {
            bt_max_audio = val.parse::<u32>().ok();
        } else if let Some(val) = trimmed.strip_prefix("A2dpOffloadEnabled: ") {
            bt_a2dp_offload = match val {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
        } else if let Some(val) = trimmed.strip_prefix("mActiveDevice: ") {
            if val != "null" && !val.is_empty() && bt_active_dev.is_none() {
                bt_active_dev = Some(val.to_string());
            }
        } else if let Some(val) = trimmed.strip_prefix("Profile: ") {
            let prof = val.trim_end_matches(':').trim();
            if !prof.is_empty() && !bt_profiles.contains(&prof.to_string()) {
                bt_profiles.push(prof.to_string());
            }
        }
    }

    Ok(AdbDeviceSensors {
        cpu_model,
        cpu_cores,
        cpu_usage_pct,
        cpu_counters,
        cpu_frequencies_mhz,
        top_processes,
        mem_total_kb: mem_value("MemTotal"),
        mem_available_kb: mem_value("MemAvailable"),
        mem_free_kb: mem_value("MemFree"),
        mem_buffers_kb: mem_value("Buffers"),
        mem_cached_kb: mem_value("Cached"),
        mem_dirty_kb: mem_value("Dirty"),
        swap_total_kb: mem_value("SwapTotal"),
        swap_free_kb: mem_value("SwapFree"),
        storage_internal_total_kb: storage_internal.map(|(total, _)| total),
        storage_internal_free_kb: storage_internal.map(|(_, free)| free),
        storage_shared_total_kb: storage_shared.map(|(total, _)| total),
        storage_shared_free_kb: storage_shared.map(|(_, free)| free),
        disk_counters,
        gpu_renderer: gpu.first().copied().unwrap_or("").to_string(),
        gpu_platform: gpu.get(1).copied().unwrap_or("").to_string(),
        battery_voltage_mv: battery_value("voltage:")
            .and_then(|value| value.parse().ok())
            .or_else(|| battery_uevent_val("VOLTAGE_NOW").and_then(|v| v.parse::<u64>().ok()).map(|uv| uv / 1000)),
        battery_health,
        battery_plugged,
        battery_pct: battery_value("level:")
            .and_then(|value| value.parse().ok())
            .or_else(|| battery_uevent_val("CAPACITY").and_then(|v| v.parse().ok())),
        battery_status,
        battery_temp_c: battery_value("temperature:")
            .and_then(|value| value.parse::<f32>().ok())
            .or_else(|| battery_uevent_val("TEMP").and_then(|v| v.parse::<f32>().ok()))
            .map(|value| {
                let temp = if value.abs() > 150.0 { value / 10.0 } else { value };
                (temp * 10.0).round() / 10.0
            }),
        battery_current_ua,
        battery_charge_counter_uah,
        battery_charge_full_uah,
        battery_charge_full_design_uah,
        battery_cycle_count,
        battery_technology,
        cpu_governor,
        cpu_available_governors,
        power_attribution,
        power_attribution_secs,
        wifi_enabled: parse_toggle("WIFI"),
        bluetooth_enabled: parse_toggle("BLUETOOTH"),
        bluetooth_name: bt_name,
        bluetooth_address: bt_address,
        bluetooth_state: bt_state,
        bluetooth_scan_mode: bt_scan_mode,
        bluetooth_connection_state: bt_conn_state,
        bluetooth_class: bt_class,
        bluetooth_uptime: bt_uptime,
        bluetooth_max_audio_devices: bt_max_audio,
        bluetooth_a2dp_offload: bt_a2dp_offload,
        bluetooth_active_device: bt_active_dev,
        bluetooth_profiles: bt_profiles,
        bluetooth_bonded_devices: bt_bonded,
        network_interfaces,
        temperatures,
        sensor_names: Vec::new(),
        uptime_secs,
        socket_total,
        socket_tcp,
        socket_udp,
        cellular_operator: section("TELEPHONY").lines().next().unwrap_or("").trim().to_string(),
        sim_operator: section("TELEPHONY").lines().nth(1).unwrap_or("").trim().to_string(),
        sim_state: section("TELEPHONY").lines().nth(2).unwrap_or("").trim().to_string(),
        cellular_network_type: section("TELEPHONY").lines().nth(3).unwrap_or("").trim().to_string(),
        cellular_numeric: section("TELEPHONY").lines().nth(4).unwrap_or("").trim().to_string(),
        cellular_country: section("TELEPHONY").lines().nth(5).unwrap_or("").trim().to_string(),
        sim_slots: parse_sim_slots(
            section("TELEPHONY").lines().nth(1).unwrap_or(""),
            section("TELEPHONY").lines().nth(2).unwrap_or(""),
            section("TELEPHONY").lines().nth(3).unwrap_or(""),
            section("TELEPHONY").lines().nth(4).unwrap_or(""),
            section("TELEPHONY").lines().nth(5).unwrap_or(""),
        ),
        baseband_version: section("TELEPHONY").lines().nth(6).unwrap_or("").trim().to_string(),
        ril_impl: section("TELEPHONY").lines().nth(7).unwrap_or("").trim().to_string(),
        mobile_data_enabled: section("TELEPHONY").lines().nth(8).and_then(|v| match v.trim() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        }),
        data_roaming_enabled: section("TELEPHONY").lines().nth(9).and_then(|v| match v.trim() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        }),
    })
}

/// Loads the mostly static Android sensor inventory only when its view is opened.
pub fn query_device_sensor_inventory(serial: &str) -> Result<Vec<String>, String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(sensors) = cache.lock().map_err(|e| e.to_string())?.get(serial).cloned() {
        return Ok(sensors);
    }

    let output = adb_cmd(
        Some(serial),
        &[
            "shell",
            "dumpsys sensorservice | sed -n '/Sensor List:/,/Fusion States:/p'; echo __FEATURES__; pm list features 2>/dev/null | grep -F android.hardware.fingerprint || true",
        ],
    )?;
    let sensors = parse_sensor_inventory(&output);
    cache.lock().map_err(|e| e.to_string())?.insert(serial.to_string(), sensors.clone());
    Ok(sensors)
}

pub fn query_device_sensor_readings(serial: &str) -> Result<Vec<AdbSensorReading>, String> {
    let output = adb_cmd(Some(serial), &["shell", "dumpsys sensorservice"])?;
    Ok(parse_sensor_readings(&output))
}

fn parse_sensor_readings(output: &str) -> Vec<AdbSensorReading> {
    let mut readings: Vec<AdbSensorReading> = Vec::new();
    let mut current: Option<String> = None;
    let mut in_events = false;
    for line in output.lines() {
        let line = line.trim();
        if line == "Recent Sensor events:" {
            in_events = true;
            continue;
        }
        if !in_events { continue; }
        if line == "Active sensors:" { break; }
        if let Some((name, _)) = line.split_once(": last ") {
            current = Some(name.trim().to_string());
            continue;
        }
        let (Some(name), Some((metadata, values))) = (current.as_ref(), line.split_once(") ")) else { continue; };
        let Some(time) = metadata.split_once("wall=").map(|(_, time)| time.trim()) else { continue; };
        let values: Vec<f64> = values.split(',').filter_map(|value| value.trim().parse::<f64>().ok()).collect();
        if values.is_empty() { continue; }
        if let Some(reading) = readings.iter_mut().find(|reading| reading.name == *name) {
            reading.values = values;
            reading.time = time.to_string();
        } else {
            readings.push(AdbSensorReading { name: name.clone(), values, time: time.to_string() });
        }
    }
    readings
}
