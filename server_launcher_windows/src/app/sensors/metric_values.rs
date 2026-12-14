fn memory_reclaimable_estimate(available: u64, free: Option<u64>) -> Option<u64> {
    free.map(|free| available.saturating_sub(free))
}

#[cfg(test)]
mod memory_quantity_tests {
    #[test]
    fn reclaimable_is_available_beyond_unallocated_memory() {
        assert_eq!(
            super::memory_reclaimable_estimate(400, Some(100)),
            Some(300)
        );
        assert_eq!(super::memory_reclaimable_estimate(100, Some(200)), Some(0));
        assert_eq!(super::memory_reclaimable_estimate(400, None), None);
    }
}

fn gpu_display_load(gpu: Option<&crate::sensors::GpuSensorInfo>) -> (Option<f32>, bool) {
    let Some(gpu) = gpu else {
        return (None, false);
    };
    if let Some(load) = gpu
        .load_pct
        .filter(|value| value.is_finite() && (0.0..=100.0).contains(value))
    {
        return (Some(load), false);
    }
    let busiest = gpu
        .engine_loads
        .iter()
        .map(|(_, load)| *load)
        .filter(|load| load.is_finite() && (0.0..=100.0).contains(load))
        .reduce(f32::max);
    (busiest, busiest.is_some())
}

#[cfg(test)]
mod gpu_display_tests {
    #[test]
    fn distinguishes_overall_load_from_busiest_engine() {
        let mut gpu = crate::sensors::GpuSensorInfo::default();
        assert_eq!(super::gpu_display_load(Some(&gpu)), (None, false));
        gpu.engine_loads = vec![("Render".into(), 12.5), ("Copy".into(), 30.0)];
        assert_eq!(super::gpu_display_load(Some(&gpu)), (Some(30.0), true));
        gpu.load_pct = Some(21.0);
        assert_eq!(super::gpu_display_load(Some(&gpu)), (Some(21.0), false));
    }
}

fn matching_temperature_limit(
    sensors: &[crate::sensors::TempSensor],
    category: crate::sensors::SensorCategory,
    value: f32,
) -> Option<f32> {
    if !value.is_finite() {
        return None;
    }
    let mut matches = sensors
        .iter()
        .filter(|sensor| sensor.category == category && sensor.temp == value);
    let sensor = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    reported_temperature_limit(sensor.crit, sensor.max)
}

fn reported_temperature_limit(crit: Option<f32>, max: Option<f32>) -> Option<f32> {
    crit.filter(|limit| limit.is_finite() && *limit > 0.0 && *limit <= 150.0)
        .or_else(|| max.filter(|limit| limit.is_finite() && *limit > 0.0 && *limit <= 150.0))
}

fn hottest_temperature_for_category(
    sensors: &[crate::sensors::TempSensor],
    category: crate::sensors::SensorCategory,
) -> Option<f32> {
    sensors
        .iter()
        .filter(|sensor| sensor.category == category)
        .map(|sensor| sensor.temp)
        .filter(|temp| temp.is_finite())
        .reduce(f32::max)
}

#[cfg(test)]
mod temperature_limit_tests {
    use crate::sensors::{SensorCategory, TempSensor};
    #[test]
    fn only_uses_a_limit_from_the_unambiguous_matching_reading() {
        let sensor = TempSensor {
            category: SensorCategory::Storage,
            temp: 40.0,
            crit: Some(90.0),
            ..Default::default()
        };
        assert_eq!(
            super::matching_temperature_limit(&[sensor.clone()], SensorCategory::Storage, 40.0),
            Some(90.0)
        );
        assert_eq!(
            super::matching_temperature_limit(&[sensor.clone()], SensorCategory::Cpu, 40.0),
            None
        );
        assert_eq!(
            super::matching_temperature_limit(
                &[sensor.clone(), sensor],
                SensorCategory::Storage,
                40.0
            ),
            None
        );
        let invalid_limit = TempSensor {
            category: SensorCategory::Storage,
            temp: 40.0,
            crit: Some(999.0),
            max: Some(200.0),
            ..Default::default()
        };
        assert_eq!(
            super::matching_temperature_limit(&[invalid_limit], SensorCategory::Storage, 40.0),
            None
        );
        assert_eq!(
            super::reported_temperature_limit(Some(999.0), Some(100.0)),
            Some(100.0)
        );
        assert_eq!(super::reported_temperature_limit(Some(0.0), None), None);
    }
}

#[cfg(test)]
mod temperature_category_tests {
    use crate::sensors::{SensorCategory, TempSensor};

    #[test]
    fn uses_sensor_category_instead_of_incidental_label_words() {
        let sensors = [
            TempSensor {
                name: "GPU Memory".into(),
                category: SensorCategory::Gpu,
                temp: 70.0,
                ..Default::default()
            },
            TempSensor {
                name: "GPU Hotspot".into(),
                category: SensorCategory::Gpu,
                temp: 72.0,
                ..Default::default()
            },
            TempSensor {
                name: "DIMM 0".into(),
                category: SensorCategory::Memory,
                temp: 43.0,
                ..Default::default()
            },
            TempSensor {
                name: "DIMM 1".into(),
                category: SensorCategory::Memory,
                temp: 51.0,
                ..Default::default()
            },
            TempSensor {
                name: "NVMe Composite".into(),
                category: SensorCategory::Storage,
                temp: 52.0,
                ..Default::default()
            },
            TempSensor {
                name: "Drive 2".into(),
                category: SensorCategory::Storage,
                temp: 60.0,
                ..Default::default()
            },
        ];
        assert_eq!(
            super::hottest_temperature_for_category(&sensors, SensorCategory::Gpu),
            Some(72.0)
        );
        assert_eq!(
            super::hottest_temperature_for_category(&sensors, SensorCategory::Memory),
            Some(51.0)
        );
        assert_eq!(
            super::hottest_temperature_for_category(&sensors, SensorCategory::Storage),
            Some(60.0)
        );
        let cpu_sensors = [
            TempSensor {
                name: "CPU Core 0".into(),
                category: SensorCategory::Cpu,
                temp: 62.0,
                ..Default::default()
            },
            TempSensor {
                name: "CPU Package".into(),
                category: SensorCategory::Cpu,
                temp: 68.0,
                ..Default::default()
            },
        ];
        assert_eq!(
            super::hottest_temperature_for_category(&cpu_sensors, SensorCategory::Cpu),
            Some(68.0)
        );
        let cpu_sensors = [
            TempSensor {
                name: "CPU Core 0".into(),
                category: SensorCategory::Cpu,
                temp: 62.0,
                ..Default::default()
            },
            TempSensor {
                name: "CPU Package".into(),
                category: SensorCategory::Cpu,
                temp: 68.0,
                ..Default::default()
            },
        ];
        assert_eq!(
            super::hottest_temperature_for_category(&cpu_sensors, SensorCategory::Cpu),
            Some(68.0)
        );
    }
}

fn disk_owns_mount(
    device: &str,
    partitions: &[crate::sensors::DiskPartitionInfo],
    source: &str,
) -> bool {
    let device = device.strip_prefix("/dev/").unwrap_or(device);
    let source = source.strip_prefix("/dev/").unwrap_or(source);
    source == device
        || partitions.iter().any(|partition| {
            source
                == partition
                    .name
                    .strip_prefix("/dev/")
                    .unwrap_or(&partition.name)
        })
}

fn mounted_storage_totals(disks: &[crate::sensors::DiskInfo]) -> (u64, u64, u64) {
    let mut seen_devices = std::collections::HashSet::new();
    disks
        .iter()
        .filter(|disk| {
            if disk.name.starts_with("/dev/") {
                seen_devices.insert(disk.name.clone())
            } else if disk.name.to_ascii_lowercase().starts_with(r"\\?\volume{") {
                seen_devices.insert(disk.name.to_ascii_lowercase())
            } else {
                true
            }
        })
        .fold((0_u64, 0_u64, 0_u64), |(total, used, available), disk| {
            (
                total.saturating_add(disk.total_bytes),
                used.saturating_add(disk.used_bytes),
                available.saturating_add(disk.available_bytes),
            )
        })
}

#[cfg(test)]
mod mounted_storage_tests {
    use crate::sensors::DiskInfo;
    #[test]
    fn mounts_match_only_the_device_or_reported_partitions() {
        use crate::sensors::DiskPartitionInfo;
        let parts = [DiskPartitionInfo {
            name: "sda1".into(),
            ..Default::default()
        }];
        assert!(super::disk_owns_mount("sda", &parts, "/dev/sda"));
        assert!(super::disk_owns_mount("sda", &parts, "/dev/sda1"));
        assert!(!super::disk_owns_mount("sda", &parts, "/dev/sdaa"));
        assert!(!super::disk_owns_mount("sda", &parts, "/dev/sdaa1"));
        assert!(!super::disk_owns_mount("sda", &parts, "/dev/mapper/root"));
        assert!(super::disk_owns_mount(
            "mapper/root",
            &[],
            "/dev/mapper/root"
        ));
    }

    #[test]
    fn totals_use_mounted_filesystems_without_duplicate_devices() {
        let disk = DiskInfo {
            name: "/dev/sda1".into(),
            total_bytes: 100,
            used_bytes: 60,
            available_bytes: 30,
            ..Default::default()
        };
        let other = DiskInfo {
            name: "/dev/sdb1".into(),
            total_bytes: 200,
            used_bytes: 50,
            available_bytes: 140,
            ..Default::default()
        };
        assert_eq!(
            super::mounted_storage_totals(&[disk.clone(), disk, other]),
            (300, 110, 170)
        );
        assert_eq!(super::mounted_storage_totals(&[]), (0, 0, 0));
    }

    #[test]
    fn counts_a_windows_volume_once_across_mount_paths() {
        let volume = r"\\?\Volume{abc123}\";
        let mounts = [
            DiskInfo {
                name: volume.into(),
                mount_point: "C:".into(),
                total_bytes: 100,
                used_bytes: 60,
                available_bytes: 40,
                ..Default::default()
            },
            DiskInfo {
                name: r"\\?\VOLUME{ABC123}\".into(),
                mount_point: "C:\\Data".into(),
                total_bytes: 100,
                used_bytes: 60,
                available_bytes: 40,
                ..Default::default()
            },
        ];
        assert_eq!(super::mounted_storage_totals(&mounts), (100, 60, 40));
    }
}

fn select_remote_interface<'a>(
    interfaces: &'a [crate::sensors::NetInterfaceInfo],
    selected: Option<&str>,
) -> Option<&'a crate::sensors::NetInterfaceInfo> {
    selected
        .and_then(|name| {
            interfaces
                .iter()
                .find(|interface| interface.name != "lo" && interface.name == name)
        })
        .or_else(|| {
            interfaces
                .iter()
                .find(|interface| interface.name != "lo" && interface.is_wireless == Some(true))
        })
        .or_else(|| interfaces.iter().find(|interface| interface.name != "lo"))
}

#[cfg(test)]
mod remote_interface_selection_tests {
    use crate::sensors::NetInterfaceInfo;
    #[test]
    fn prefers_selected_then_wifi_and_handles_removed_adapters() {
        let networks = vec![
            NetInterfaceInfo {
                name: "lo".into(),
                ..Default::default()
            },
            NetInterfaceInfo {
                name: "eth0".into(),
                ..Default::default()
            },
            NetInterfaceInfo {
                name: "wlan0".into(),
                is_wireless: Some(true),
                ..Default::default()
            },
        ];
        assert_eq!(
            super::select_remote_interface(&networks, None)
                .unwrap()
                .name,
            "wlan0"
        );
        assert_eq!(
            super::select_remote_interface(&networks, Some("eth0"))
                .unwrap()
                .name,
            "eth0"
        );
        assert_eq!(
            super::select_remote_interface(&networks, Some("removed"))
                .unwrap()
                .name,
            "wlan0"
        );
        assert!(super::select_remote_interface(&networks[..1], None).is_none());
    }
}

fn telemetry_capacity(interval_secs: u32) -> usize {
    if interval_secs == 0 {
        60
    } else {
        (60 / interval_secs as usize).max(1)
    }
}

fn push_telemetry<T>(history: &mut VecDeque<T>, value: T, capacity: usize) {
    while history.len() >= capacity {
        history.pop_front();
    }
    history.push_back(value);
}
