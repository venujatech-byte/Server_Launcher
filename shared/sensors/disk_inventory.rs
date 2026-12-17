#[cfg_attr(windows, allow(unused_mut))]
fn disk_stat_rates(previous: &HashMap<String, (u64, u64)>, current: &HashMap<String, (u64, u64)>, elapsed: f64) -> HashMap<String, (f64, f64)> {
    current.iter().filter_map(|(device, &totals)| {
        let baseline = previous.get(device).copied()?;
        if !elapsed.is_finite() || elapsed <= 0.0 || totals.0 < baseline.0 || totals.1 < baseline.1 { return None; }
        Some((device.clone(), counter_rates(Some(baseline), totals, elapsed)))
    }).collect()
}

#[cfg(test)]
mod disk_stat_rate_tests {
    use std::collections::HashMap;

    #[test]
    fn stacked_disks_are_not_physical_devices() {
        let root = std::env::temp_dir().join(format!("server-launcher-block-{}", std::process::id()));
        let slaves = root.join("slaves");
        std::fs::create_dir_all(&slaves).unwrap();
        assert!(super::disk_has_no_slaves(&root));
        std::fs::write(slaves.join("sda"), "").unwrap();
        assert!(!super::disk_has_no_slaves(&root));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(!super::disk_has_no_slaves(&root));
    }

    #[test]
    fn diskstats_ignore_malformed_counters_without_losing_following_devices() {
        let parsed = super::parse_proc_diskstats("8 0 sda 1 2 bad 4 5 6 7\n8 16 sdb 1 2 3 4 5 6 7\n");
        assert!(!parsed.contains_key("sda"));
        assert_eq!(parsed["sdb"], (3 * 512, 7 * 512));
    }

    #[test]
    fn rates_keep_distinct_device_baselines_and_handle_new_devices() {
        let previous = HashMap::from([("sda".into(), (100, 200)), ("sda1".into(), (50, 80)), ("sdaa".into(), (1, 1))]);
        let current = HashMap::from([("sda".into(), (300, 400)), ("sda1".into(), (150, 180)), ("sdaa".into(), (21, 11)), ("sdb".into(), (900, 900))]);
        let rates = super::disk_stat_rates(&previous, &current, 2.0);
        assert_eq!(rates["sda"], (100.0, 100.0));
        assert_eq!(rates["sda1"], (50.0, 50.0));
        assert_eq!(rates["sdaa"], (10.0, 5.0));
        assert!(!rates.contains_key("sdb"));
        assert!(!super::disk_stat_rates(&current, &previous, 2.0).contains_key("sda"));
        assert_eq!(super::disk_stat_rates(&current, &current, 2.0)["sda"], (0.0, 0.0));
    }
}

#[cfg_attr(windows, allow(unused_mut))]
fn disk_has_no_slaves(path: &std::path::Path) -> bool {
    std::fs::read_dir(path.join("slaves")).map(|mut entries| entries.next().is_none()).unwrap_or(false)
}

pub fn collect_physical_disks() -> Vec<PhysicalDiskInfo> {
    let mut physical_disks = Vec::new();
    #[cfg(target_os = "linux")]
    if let Ok(entries) = fs::read_dir("/sys/block") {
        let mut dev_names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| is_base_physical_disk(name) && disk_has_no_slaves(&std::path::Path::new("/sys/block").join(name)))
            .collect();
        dev_names.sort();

        for dev in dev_names {
            let p = format!("/sys/block/{}", dev);
            let size_bytes = fs::read_to_string(format!("{}/size", p))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0)
                .saturating_mul(512);

            if size_bytes == 0 {
                continue;
            }

            let mut model = "Unknown Drive".to_string();
            for model_path in &[format!("{}/device/model", p), format!("{}/device/name", p)] {
                if let Ok(m) = fs::read_to_string(model_path) {
                    let trimmed = m.trim();
                    if !trimmed.is_empty() {
                        model = trimmed.to_string();
                        break;
                    }
                }
            }

            let is_ssd = fs::read_to_string(format!("{}/queue/rotational", p))
                .ok()
                .and_then(|s| match s.trim() { "0" => Some(true), "1" => Some(false), _ => None })
                .or_else(|| dev.starts_with("nvme").then_some(true));

            let mut partitions = Vec::new();
            if let Ok(sub_entries) = fs::read_dir(&p) {
                let mut p_names: Vec<String> = sub_entries
                    .filter_map(|e| e.ok())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .collect();
                p_names.sort();

                for p_name in p_names {
                    let part_file = format!("{}/{}/partition", p, p_name);
                    if let Ok(num_str) = fs::read_to_string(&part_file) {
                        let num = num_str.trim().parse::<u32>().unwrap_or(0);
                        let part_size = fs::read_to_string(format!("{}/{}/size", p, p_name))
                            .ok()
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .unwrap_or(0)
                            .saturating_mul(512);
                        partitions.push(DiskPartitionInfo {
                            name: p_name,
                            size_bytes: part_size,
                            partition_num: num,
                        });
                    }
                }
            }
            partitions.sort_by_key(|p| p.partition_num);

            let bus_interface = Path::new(&format!("{}/device/subsystem", p))
                .canonicalize()
                .ok()
                .and_then(|path| path.file_name().map(|name| name.to_string_lossy().to_string()))
                .map(|bus| match bus.as_str() {
                    "nvme" => "NVMe".to_string(),
                    "scsi" => "SCSI".to_string(),
                    "virtio" => "VirtIO".to_string(),
                    other => other.to_uppercase(),
                })
                .unwrap_or_default();
            let discard_supported = fs::read_to_string(format!("{}/queue/discard_max_bytes", p))
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok())
                .map(|limit| limit > 0);
            let smart_status = Command::new("timeout")
                .args(["3s", "smartctl", "-H", "-j", "-n", "standby", &format!("/dev/{dev}")])
                .output()
                .ok()
                .and_then(|output| serde_json::from_slice::<serde_json::Value>(&output.stdout).ok())
                .and_then(|report| {
                    report["smart_status"]["passed"]
                        .as_bool()
                        .or_else(|| report["nvme_smart_health_information_log"]["critical_warning"].as_u64().map(|warning| warning == 0))
                })
                .map(|passed| if passed { "PASSED" } else { "WARNING" }.to_string())
                .unwrap_or_default();

            let partition_count = Some(partitions.len());
            physical_disks.push(PhysicalDiskInfo {
                name: dev,
                model,
                bus_interface,
                smart_status,
                discard_supported,
                total_bytes: size_bytes,
                is_ssd,
                partition_count,
                partitions,
                read_rate_bps: 0.0,
                write_rate_bps: 0.0,
                disk_rates_available: false,
            });
        }
    }
    physical_disks
}
