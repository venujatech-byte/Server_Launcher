/// Disconnects a wireless ADB target (IP:Port).
pub fn disconnect_wireless(target: &str) -> Result<String, String> {
    adb_cmd(None, &["disconnect", target])
}

/// Restarts ADB daemon on target device listening on specified TCP port (typically 5555).
pub fn enable_tcpip(serial: &str, port: u16) -> Result<String, String> {
    let port_str = port.to_string();
    adb_cmd(Some(serial), &["tcpip", &port_str])
}

/// Reverts target device from TCP/IP mode back to USB debugging mode.
pub fn reset_to_usb(serial: &str) -> Result<String, String> {
    adb_cmd(Some(serial), &["usb"])
}

/// Pairs with an Android 11+ wireless debugging target using pairing code.
pub fn pair_wireless(target: &str, pairing_code: &str) -> Result<String, String> {
    adb_cmd(None, &["pair", target, pairing_code])
}

/// Queries comprehensive telemetry from an online Android device.
pub fn query_telemetry(serial: &str) -> AdbDeviceTelemetry {
    let mut telem = AdbDeviceTelemetry::default();

    // 1. Query Android build properties via getprop
    if let Ok(props_raw) = adb_cmd(Some(serial), &["shell", "getprop"]) {
        for line in props_raw.lines() {
            if let Some((k, v)) = parse_getprop_line(line) {
                match k {
                    "ro.product.model" => telem.model = v.to_string(),
                    "ro.product.manufacturer" => telem.manufacturer = v.to_string(),
                    "ro.product.brand" => telem.brand = v.to_string(),
                    "ro.build.version.release" => telem.android_version = v.to_string(),
                    "ro.build.version.sdk" => telem.api_level = v.parse::<u32>().unwrap_or(0),
                    "ro.build.version.security_patch" => telem.security_patch = v.to_string(),
                    "ro.build.display.id" => telem.build_id = v.to_string(),
                    "ro.product.cpu.abi" => telem.cpu_abi = v.to_string(),
                    _ => {}
                }
            }
        }
    }

    // 2. Query Battery telemetry via dumpsys battery
    if let Ok(bat_raw) = adb_cmd(Some(serial), &["shell", "dumpsys", "battery"]) {
        for line in bat_raw.lines() {
            let line = line.trim();
            if let Some(val) = line.strip_prefix("level:") {
                telem.battery_pct = val.trim().parse::<f32>().ok();
            } else if let Some(val) = line.strip_prefix("temperature:") {
                if let Ok(t) = val.trim().parse::<f32>() {
                    let temp = if t.abs() > 150.0 { t / 10.0 } else { t };
                    telem.battery_temp_c = Some((temp * 10.0).round() / 10.0);
                }
            } else if let Some(val) = line.strip_prefix("status:") {
                telem.battery_status = match val.trim() {
                    "2" => Some("Charging (AC/USB)".to_string()),
                    "3" => Some("Discharging".to_string()),
                    "4" => Some("Not Charging".to_string()),
                    "5" => Some("Full (100%)".to_string()),
                    _ => Some("Unknown".to_string()),
                };
            }
        }
    }

    // 3. Screen display resolution & density
    if let Ok(wm_size) = adb_cmd(Some(serial), &["shell", "wm", "size"]) {
        if let Some(res) = wm_size.split(':').nth(1) {
            telem.screen_res = res.trim().to_string();
        }
    }
    if let Ok(wm_density) = adb_cmd(Some(serial), &["shell", "wm", "density"]) {
        if let Some(dpi) = wm_density.split(':').nth(1) {
            telem.screen_dpi = format!("{} DPI", dpi.trim());
        }
    }

    // 4. SELinux & Root status
    if let Ok(selinux) = adb_cmd(Some(serial), &["shell", "getenforce"]) {
        telem.selinux = selinux.trim().to_string();
    }
    telem.is_rooted = adb_cmd(Some(serial), &["shell", "su", "-c", "id"]).map(|s| s.contains("uid=0")).unwrap_or(false);

    // Query each mount independently; Samsung df may fail the whole multi-path request.
    for path in ["/data", "/storage/emulated/0", "/sdcard"] {
        if let Ok(df_raw) = adb_cmd(Some(serial), &["shell", "df", "-k", path]) {
            for line in df_raw.lines() {
                let Some((mount, total_kb, free_kb)) = parse_android_df_line(line) else { continue; };
                if mount.starts_with("/data") && telem.storage_internal_total_gb.is_none() {
                    telem.storage_internal_total_gb = Some((total_kb as f32 / (1024.0 * 1024.0) * 10.0).round() / 10.0);
                    telem.storage_internal_free_gb = Some((free_kb as f32 / (1024.0 * 1024.0) * 10.0).round() / 10.0);
                } else if mount.starts_with("/storage/emulated") && telem.storage_sdcard_total_gb.is_none() {
                    telem.storage_sdcard_total_gb = Some((total_kb as f32 / (1024.0 * 1024.0) * 10.0).round() / 10.0);
                    telem.storage_sdcard_free_gb = Some((free_kb as f32 / (1024.0 * 1024.0) * 10.0).round() / 10.0);
                }
            }
        }
    }
    if telem.storage_sdcard_total_gb.is_none() && telem.storage_internal_total_gb.is_some() {
        telem.storage_sdcard_total_gb = telem.storage_internal_total_gb;
        telem.storage_sdcard_free_gb = telem.storage_internal_free_gb;
    }

    // 6. System Uptime
    if let Ok(up_raw) = adb_cmd(Some(serial), &["shell", "cat", "/proc/uptime"]) {
        if let Some(first) = up_raw.split_whitespace().next() {
            if let Ok(secs) = first.parse::<f64>() {
                telem.uptime_secs = secs as u64;
            }
        }
    }

    telem
}
