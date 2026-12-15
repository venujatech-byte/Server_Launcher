#[cfg(test)]
mod single_gpu_load_tests {
    use super::GpuSensorInfo;

    #[test]
    fn only_reports_a_valid_reading_for_one_adapter() {
        let gpu = GpuSensorInfo { load_pct: Some(42.0), ..Default::default() };
        assert_eq!(super::single_gpu_load(&[gpu.clone()]), Some(42.0));
        assert_eq!(super::single_gpu_load(&[gpu.clone(), gpu]), None);
        assert_eq!(super::single_gpu_load(&[GpuSensorInfo::default()]), None);
        assert_eq!(super::single_gpu_load(&[GpuSensorInfo { load_pct: Some(f32::NAN), ..Default::default() }]), None);
    }
}

fn nvidia_probe_due(last_failure: Option<Instant>, now: Instant) -> bool {
    last_failure.is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_secs(30))
}

fn normalize_pci_address(address: &str) -> Option<String> {
    let (domain, rest) = address.trim().split_once(':')?;
    let (bus, slot) = rest.split_once(':')?;
    let (device, function) = slot.split_once('.')?;
    let (domain, bus, device, function) = (u16::from_str_radix(domain, 16).ok()?, u8::from_str_radix(bus, 16).ok()?, u8::from_str_radix(device, 16).ok()?, u8::from_str_radix(function, 16).ok()?);
    if device > 0x1f || function > 7 { return None; }
    Some(format!("{domain:04x}:{bus:02x}:{device:02x}.{function:x}"))
}

fn parse_nvidia_metric(value: &str, min: f32, max: f32) -> Option<f32> {
    value.parse::<f32>().ok().filter(|value| value.is_finite() && (min..=max).contains(value))
}

#[cfg(test)]
mod gpu_pci_address_tests {
    #[test]
    fn nvidia_probe_retries_after_a_cooldown() {
        let now = std::time::Instant::now();
        assert!(super::nvidia_probe_due(None, now));
        assert!(!super::nvidia_probe_due(Some(now), now + std::time::Duration::from_secs(29)));
        assert!(super::nvidia_probe_due(Some(now), now + std::time::Duration::from_secs(30)));
    }
    #[test]
    fn normalizes_nvidia_and_linux_addresses_without_conflating_devices() {
        assert_eq!(super::normalize_pci_address("00000000:01:00.0"), Some("0000:01:00.0".into()));
        assert_eq!(super::normalize_pci_address("0000:02:00.0"), Some("0000:02:00.0".into()));
        assert_eq!(super::normalize_pci_address("0000:01:20.0"), None);
        assert_eq!(super::normalize_pci_address("[N/A]"), None);
    }
    #[test]
    fn rejects_invalid_nvidia_values() {
        assert_eq!(super::parse_nvidia_metric("N/A", 0.0, 100.0), None);
        assert_eq!(super::parse_nvidia_metric("NaN", 0.0, 100.0), None);
        assert_eq!(super::parse_nvidia_metric("101", 0.0, 100.0), None);
        assert_eq!(super::parse_nvidia_metric("42.5", 0.0, 100.0), Some(42.5));
        assert_eq!(super::parse_nvidia_metric("12500", 0.0, f32::MAX), Some(12500.0));
    }

    #[test]
    fn accepts_only_valid_battery_percentages() {
        assert_eq!(super::parse_battery_percentage(&serde_json::json!(0)), Some(0.0));
        assert_eq!(super::parse_battery_percentage(&serde_json::json!(100)), Some(100.0));
        assert_eq!(super::parse_battery_percentage(&serde_json::json!(-1)), None);
        assert_eq!(super::parse_battery_percentage(&serde_json::json!(101)), None);
    }
}

fn detect_gpus() -> Vec<GpuSensorInfo> {
    let mut gpus = Vec::new();
    let mut nvidia_devices = std::collections::HashSet::new();

    // 1. Check NVIDIA via nvidia-smi if available
    if NVIDIA_SMI_LAST_FAILURE.lock().map(|last| nvidia_probe_due(*last, Instant::now())).unwrap_or(true) {
        let nvidia_out = Command::new("nvidia-smi")
            .args([
                "--query-gpu=name,temperature.gpu,utilization.gpu,utilization.memory,memory.used,memory.total,clocks.current.graphics,clocks.current.memory,power.draw,power.limit,pci.bus_id",
                "--format=csv,noheader,nounits"
            ])
            .output();

        match nvidia_out {
            Ok(out) if out.status.success() => {
                if let Ok(mut last) = NVIDIA_SMI_LAST_FAILURE.lock() { *last = None; }
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines() {
                    let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
                    if parts.len() >= 6 {
                        let name = parts[0];
                        if name.is_empty() { continue; }
                        let temp = parse_nvidia_metric(parts[1], -40.0, 150.0);
                        let load_pct = parse_nvidia_metric(parts[2], 0.0, 100.0);
                        let memory = match (parts[4].parse::<u64>().ok(), parts[5].parse::<u64>().ok()) {
                            (Some(used), Some(total)) if total > 0 && used <= total => (Some(used), Some(total)),
                            _ => (None, None),
                        };
                        let clock_mhz = parts.get(6).and_then(|s| s.parse::<u32>().ok()).filter(|value| *value > 0);
                        let mem_clock_mhz = parts.get(7).and_then(|s| s.parse::<u32>().ok()).filter(|value| *value > 0);
                        let power_watts = parts.get(8).and_then(|s| parse_nvidia_metric(s, 0.0, f32::MAX));
                        let power_limit_watts = parts.get(9).and_then(|s| parse_nvidia_metric(s, 0.0, f32::MAX));

                        let pci = parts.get(10).and_then(|value| normalize_pci_address(value));
                        if let Some(address) = &pci { nvidia_devices.insert(address.clone()); }
                        gpus.push(GpuSensorInfo { device_path: pci.map(|address| format!("pci:{address}")).unwrap_or_default(), engine_loads: Vec::new(),
                            name: name.to_owned(),
                            load_pct,
                            temp,
                            mem_used_mb: memory.0,
                            mem_total_mb: memory.1,
                            clock_mhz,
                            mem_clock_mhz,
                            power_watts,
                            power_limit_watts,
                            driver: "NVIDIA Proprietary".to_string(),
                        });
                    }
                }
            }
            _ => {
                if let Ok(mut last) = NVIDIA_SMI_LAST_FAILURE.lock() { *last = Some(Instant::now()); }
            }
        }
    }

    // 2. Check Linux DRM cards (Intel, AMD, NVIDIA Nouveau, VirtIO, etc.)
    #[cfg(target_os = "linux")]
    {
        let drm_dir = Path::new("/sys/class/drm");
        if drm_dir.exists() {
            if let Ok(entries) = fs::read_dir(drm_dir) {
                let mut card_entries: Vec<_> = entries
                    .flatten()
                    .filter(|e| {
                        let fname = e.file_name().to_string_lossy().to_string();
                        fname.starts_with("card") && !fname.contains('-')
                    })
                    .collect();
                card_entries.sort_by_key(|e| e.file_name());

                for e in card_entries {
                    let dev = e.path().join("device");
                    let vendor = fs::read_to_string(dev.join("vendor")).unwrap_or_default().trim().to_lowercase();

                    let pci_address = fs::canonicalize(&dev).ok().and_then(|path| path.file_name().and_then(|name| name.to_str()).and_then(normalize_pci_address));
                    if vendor == "0x10de" && pci_address.as_ref().is_some_and(|address| nvidia_devices.contains(address)) {
                        continue;
                    }

                    let driver_name = fs::read_link(dev.join("driver"))
                        .ok()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                        .unwrap_or_default();

                    let device_id = fs::read_to_string(dev.join("device")).unwrap_or_default().trim().to_lowercase();

                    let vendor_name = match vendor.as_str() {
                        "0x8086" => match device_id.as_str() {
                            "0x3184" => "Intel UHD 605",
                            "0x3185" => "Intel UHD 600",
                            "0x3e92" | "0x3e98" | "0x3e9b" => "Intel UHD 630",
                            "0x5912" | "0x5916" | "0x5917" => "Intel HD 620",
                            "0x9a49" | "0x9a40" => "Intel Iris Xe",
                            _ => if driver_name == "xe" { "Intel Arc / Xe" } else { "Intel Graphics" },
                        },
                        "0x1002" => "AMD Radeon",
                        "0x10de" => "NVIDIA GPU",
                        "0x1af4" => "VirtIO GPU",
                        "0x15ad" => "VMware SVGA",
                        "0x1ab8" => "Parallels GPU",
                        "0x1234" => "QEMU VGA",
                        "0x1a03" => "ASPEED BMC",
                        "0x13d3" | "0x14e4" => "Broadcom GPU",
                        "0x13b5" => "ARM Mali",
                        "0x5143" => "Adreno GPU",
                        _ => {
                            if !driver_name.is_empty() {
                                match driver_name.as_str() {
                                    "i915" | "xe" => "Intel Graphics",
                                    "amdgpu" | "radeon" => "AMD Radeon",
                                    "nouveau" => "NVIDIA Nouveau",
                                    "virtio-pci" | "virtio_gpu" => "VirtIO GPU",
                                    "v3d" | "vc4" => "Raspberry Pi GPU",
                                    "panfrost" | "lima" => "ARM Mali",
                                    _ => "Integrated GPU",
                                }
                            } else {
                                "Integrated GPU"
                            }
                        }
                    };

                    // Check frequency across all DRM / i915 / gt0 interfaces
                    let freq_mhz = fs::read_to_string(e.path().join("gt_act_freq_mhz"))
                        .or_else(|_| fs::read_to_string(e.path().join("gt/gt0/rps_act_freq_mhz")))
                        .or_else(|_| fs::read_to_string(e.path().join("gt_cur_freq_mhz")))
                        .or_else(|_| fs::read_to_string(e.path().join("gt/gt0/rps_cur_freq_mhz")))
                        .or_else(|_| fs::read_to_string(dev.join("gt_act_freq_mhz")))
                        .or_else(|_| fs::read_to_string(dev.join("gt_cur_freq_mhz")))
                        .ok()
                        .and_then(|s| s.trim().parse::<f32>().ok())
                        .filter(|mhz| mhz.is_finite() && *mhz > 0.0 && *mhz <= u32::MAX as f32);

                    // Clock frequency is not a utilization counter.
                    let load_pct = fs::read_to_string(dev.join("gpu_busy_percent"))
                        .ok().and_then(|value| value.trim().parse::<f32>().ok())
                        .filter(|value| value.is_finite() && (0.0..=100.0).contains(value));

                    // DRM drivers expose VRAM counters when the device has a
                    // queryable local-memory pool (for example amdgpu).
                    let memory_mb = |names: &[&str]| {
                        names.iter().find_map(|name| {
                            fs::read_to_string(dev.join(name)).ok()?.trim().parse::<u64>().ok()
                        }).map(|bytes| bytes / (1024 * 1024))
                    };
                    let mem_used_mb = memory_mb(&["mem_info_vram_used", "mem_info_lmem_used"]);
                    let mem_total_mb = memory_mb(&["mem_info_vram_total", "mem_info_lmem_total"]);

                    let mut core_clock = freq_mhz.map(|f| f as u32);
                    let mut mem_clock = None;
                    let mut power_watts = None;
                    let mut card_temp = None;

                    let hwmon_p = dev.join("hwmon");
                    if hwmon_p.exists() {
                        if let Ok(entries) = fs::read_dir(&hwmon_p) {
                            for hwe in entries.flatten() {
                                let hp = hwe.path();
                                if card_temp.is_none() {
                                    if let Ok(s) = fs::read_to_string(hp.join("temp1_input")).or_else(|_| fs::read_to_string(hp.join("temp2_input"))) {
                                        if let Ok(raw) = s.trim().parse::<f32>() {
                                            let t = millidegrees_to_celsius(raw);
                                            if t >= -40.0 && t <= 150.0 {
                                                card_temp = Some(t);
                                            }
                                        }
                                    }
                                }
                                if power_watts.is_none() {
                                    if let Ok(s) = fs::read_to_string(hp.join("power1_average"))
                                        .or_else(|_| fs::read_to_string(hp.join("power1_input")))
                                    {
                                        power_watts = linux_micro_value(&s).filter(|watts| *watts >= 0.0);
                                    }
                                }
                                if core_clock.is_none() {
                                    if let Ok(s) = fs::read_to_string(hp.join("freq1_input")) {
                                        if let Ok(hz) = s.trim().parse::<u64>() {
                                            core_clock = Some((hz / 1_000_000) as u32);
                                        }
                                    }
                                }
                                if mem_clock.is_none() {
                                    if let Ok(s) = fs::read_to_string(hp.join("freq2_input")) {
                                        if let Ok(hz) = s.trim().parse::<u64>() {
                                            mem_clock = Some((hz / 1_000_000) as u32);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Check AMD pp_dpm_sclk if still no core clock
                    if core_clock.is_none() {
                        if let Ok(s) = fs::read_to_string(dev.join("pp_dpm_sclk")) {
                            for line in s.lines() {
                                if line.contains('*') {
                                    let parts: Vec<&str> = line.split_whitespace().collect();
                                    for p in parts {
                                        if p.ends_with("mhz") || p.ends_with("MHz") {
                                            let num_str = p.trim_end_matches(|c: char| !c.is_ascii_digit());
                                            if let Ok(val) = num_str.parse::<u32>() {
                                                core_clock = Some(val);
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let driver_label = if !driver_name.is_empty() {
                        format!("Linux DRM ({})", driver_name)
                    } else {
                        "Direct Rendering Manager (DRM)".to_string()
                    };

                    gpus.push(GpuSensorInfo { device_path: fs::canonicalize(&dev).unwrap_or_else(|_| dev.clone()).to_string_lossy().into_owned(), engine_loads: Vec::new(),
                        name: vendor_name.to_string(),
                        load_pct,
                        temp: card_temp,
                        mem_used_mb,
                        mem_total_mb,
                        clock_mhz: core_clock,
                        mem_clock_mhz: mem_clock,
                        power_watts,
                        power_limit_watts: None,
                        driver: driver_label,
                    });
                }
            }
        }

        // 3. PCI fallback if no GPUs detected yet (headless servers, minimal kernels without DRM sysfs)
        if gpus.is_empty() {
            let pci_dir = Path::new("/sys/bus/pci/devices");
            if pci_dir.exists() {
                if let Ok(entries) = fs::read_dir(pci_dir) {
                    for e in entries.flatten() {
                        let p = e.path();
                        if let Ok(class_str) = fs::read_to_string(p.join("class")) {
                            let class_hex = class_str.trim();
                            // PCI class 0x03xxxx = Display controller
                            if class_hex.starts_with("0x03") {
                                let vendor = fs::read_to_string(p.join("vendor")).unwrap_or_default().trim().to_lowercase();
                                let vendor_name = match vendor.as_str() {
                                    "0x8086" => "Intel Graphics Controller",
                                    "0x1002" => "AMD Radeon Display Controller",
                                    "0x10de" => "NVIDIA Display Controller",
                                    "0x1af4" => "VirtIO GPU Accelerator",
                                    "0x15ad" => "VMware SVGA II Adapter",
                                    "0x1234" => "QEMU Standard VGA",
                                    "0x1a03" => "ASPEED Graphics (BMC)",
                                    _ => "Standard PCI VGA/Display Controller",
                                };
                                let driver_name = fs::read_link(p.join("driver"))
                                    .ok()
                                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                                    .unwrap_or_else(|| "PCI Display Driver".to_string());

                                gpus.push(GpuSensorInfo { device_path: String::new(), engine_loads: Vec::new(),
                                    name: vendor_name.to_string(),
                                    load_pct: None,
                                    temp: None,
                                    mem_used_mb: None,
                                    mem_total_mb: None,
                                    clock_mhz: None,
                                    mem_clock_mhz: None,
                                    power_watts: None,
                                    power_limit_watts: None,
                                    driver: format!("PCI Subsystem ({})", driver_name),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    gpus
}

#[cfg_attr(windows, allow(unused_mut))]
pub fn detect_displays() -> Vec<DisplayInfo> {
    let mut displays = Vec::new();

    #[cfg(target_os = "linux")]
    {
        let drm_dir = Path::new("/sys/class/drm");
        if drm_dir.exists() {
            if let Ok(entries) = fs::read_dir(drm_dir) {
                let mut conn_entries: Vec<_> = entries
                    .flatten()
                    .filter(|e| {
                        let fname = e.file_name().to_string_lossy().to_string();
                        fname.starts_with("card") && fname.contains('-')
                    })
                    .collect();
                conn_entries.sort_by_key(|e| e.file_name());

                for e in conn_entries {
                    let p = e.path();
                    let raw_name = e.file_name().to_string_lossy().to_string();
                    let status_p = p.join("status");
                    let status = fs::read_to_string(&status_p).unwrap_or_default().trim().to_lowercase();
                    if status != "connected" {
                        continue;
                    }

                    let name = raw_name
                        .split_once('-')
                        .map(|(_, conn)| conn.to_string())
                        .unwrap_or(raw_name.clone());

                    let connector_type = if name.starts_with("eDP") {
                        "eDP".to_string()
                    } else if name.starts_with("HDMI") {
                        "HDMI".to_string()
                    } else if name.starts_with("DP") {
                        "DisplayPort".to_string()
                    } else if name.starts_with("DVI") {
                        "DVI".to_string()
                    } else if name.starts_with("VGA") {
                        "VGA".to_string()
                    } else {
                        name.clone()
                    };

                    displays.push(DisplayInfo {
                        name,
                        resolution: "Not reported".to_string(),
                        refresh_hz: 0.0,
                        connector_type,
                    });
                }
            }
        }
    }

    displays
}

fn parse_windows_display(controller: &serde_json::Value) -> Option<DisplayInfo> {
    let dimension = |key: &str| controller[key].as_u64().and_then(|value| u32::try_from(value).ok()).filter(|value| *value > 0);
    let (width, height) = (dimension("CurrentHorizontalResolution")?, dimension("CurrentVerticalResolution")?);
    let refresh_hz = dimension("CurrentRefreshRate").map_or(0.0, |value| value as f32);
    Some(DisplayInfo {
        name: controller["Name"].as_str().unwrap_or("Display").to_string(),
        resolution: format!("{width} × {height}"),
        refresh_hz,
        connector_type: "Not reported".into(),
        ..Default::default()
    })
}

fn parse_windows_displays(controllers: &serde_json::Value) -> Vec<DisplayInfo> {
    controllers.as_array().map(|items| items.iter().filter_map(parse_windows_display).collect()).unwrap_or_default()
}
