fn millidegrees_to_celsius(value: f32) -> f32 { value / 1000.0 }

fn parse_reported_temperature(value: &serde_json::Value) -> Option<f32> {
    value.as_f64().filter(|value| value.is_finite() && (-40.0..=150.0).contains(value)).map(|value| value as f32)
}

fn parse_battery_percentage(value: &serde_json::Value) -> Option<f32> {
    value.as_f64().filter(|value| value.is_finite() && (0.0..=100.0).contains(value)).map(|value| value as f32)
}

fn hottest_temperature(current: Option<f32>, candidate: f32) -> Option<f32> {
    Some(current.map_or(candidate, |value| value.max(candidate)))
}

fn apply_unambiguous_gpu_temperature(gpus: &mut [GpuSensorInfo], temperatures: &[f32]) {
    if let ([gpu], [temperature]) = (gpus, temperatures) {
        if gpu.temp.is_none() { gpu.temp = Some(*temperature); }
    }
}

#[cfg(test)]
mod gpu_temperature_matching_tests {
    use super::{apply_unambiguous_gpu_temperature, GpuSensorInfo};

    #[test]
    fn only_attaches_one_temperature_to_one_unreported_gpu() {
        let mut gpus = vec![GpuSensorInfo::default()];
        apply_unambiguous_gpu_temperature(&mut gpus, &[56.0]);
        assert_eq!(gpus[0].temp, Some(56.0));
    }

    #[test]
    fn leaves_multiple_gpus_or_temperatures_unmatched() {
        let mut gpus = vec![GpuSensorInfo::default(), GpuSensorInfo::default()];
        apply_unambiguous_gpu_temperature(&mut gpus, &[56.0]);
        assert!(gpus.iter().all(|gpu| gpu.temp.is_none()));
        apply_unambiguous_gpu_temperature(&mut gpus[..1], &[56.0, 60.0]);
        assert!(gpus[0].temp.is_none());
    }

    #[test]
    fn preserves_gpu_specific_temperature() {
        let mut gpus = vec![GpuSensorInfo { temp: Some(50.0), ..Default::default() }];
        apply_unambiguous_gpu_temperature(&mut gpus, &[56.0]);
        assert_eq!(gpus[0].temp, Some(50.0));
    }
}

#[cfg_attr(windows, allow(unused_mut))]
pub fn collect_hwmon_sensors() -> Vec<TempSensor> {
    let mut result = Vec::new();

    #[cfg(target_os = "linux")]
    {
        let hwmon_dir = Path::new("/sys/class/hwmon");
        if hwmon_dir.exists() {
            if let Ok(entries) = fs::read_dir(hwmon_dir) {
                let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                paths.sort();

                for p in paths {
                    let chip = fs::read_to_string(p.join("name"))
                        .map(|s| s.trim().to_string())
                        .unwrap_or_else(|_| p.file_name().unwrap_or_default().to_string_lossy().to_string());

                    if let Ok(files) = fs::read_dir(&p) {
                        let mut temp_files: Vec<_> = files.flatten().map(|e| e.path()).collect();
                        temp_files.sort();

                        for tf in temp_files {
                            let fname = tf.file_name().unwrap_or_default().to_string_lossy();
                            if fname.starts_with("temp") && fname.ends_with("_input") {
                                let prefix = fname.trim_end_matches("_input");
                                let label_path = p.join(format!("{}_label", prefix));
                                let label = fs::read_to_string(&label_path)
                                    .map(|s| s.trim().to_string())
                                    .unwrap_or_else(|_| prefix.to_string());

                                let crit_path = p.join(format!("{}_crit", prefix));
                                let crit = fs::read_to_string(&crit_path)
                                    .ok()
                                    .and_then(|s| s.trim().parse::<f32>().ok())
                                    .map(|v| v / 1000.0);

                                let max_path = p.join(format!("{}_max", prefix));
                                let max = fs::read_to_string(&max_path)
                                    .ok()
                                    .and_then(|s| s.trim().parse::<f32>().ok())
                                    .map(|v| v / 1000.0);

                                if let Ok(val_str) = fs::read_to_string(&tf) {
                                    if let Ok(raw_val) = val_str.trim().parse::<f32>() {
                                        let temp = millidegrees_to_celsius(raw_val);
                                        // Ignore absurd disconnected sensor readings like -273 or 65261
                                        if temp >= -40.0 && temp <= 150.0 {
                                            let cat = categorize_sensor(&label, &chip);
                                            result.push(TempSensor {
                                                name: label,
                                                chip: chip.clone(),
                                                temp,
                                                max,
                                                crit,
                                                category: cat,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Also check /sys/class/thermal if hwmon had few sensors
        if result.len() < 3 {
            let thermal_dir = Path::new("/sys/class/thermal");
            if thermal_dir.exists() {
                if let Ok(entries) = fs::read_dir(thermal_dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        if name.starts_with("thermal_zone") {
                            let type_str = fs::read_to_string(path.join("type"))
                                .map(|s| s.trim().to_string())
                                .unwrap_or_else(|_| name.to_string());
                            if let Ok(temp_str) = fs::read_to_string(path.join("temp")) {
                                if let Ok(raw) = temp_str.trim().parse::<f32>() {
                                    let temp = millidegrees_to_celsius(raw);
                                    if temp >= -40.0 && temp <= 150.0 {
                                        let cat = categorize_sensor(&type_str, "thermal_zone");
                                        result.push(TempSensor {
                                            name: type_str,
                                            chip: "thermal_zone".to_string(),
                                            temp,
                                            max: None,
                                            crit: None,
                                            category: cat,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    result
}

fn parse_fan_rpm(value: &str) -> Option<f32> {
    let rpm = value.trim().parse::<f32>().ok()?;
    (rpm.is_finite() && (0.0..=100_000.0).contains(&rpm)).then_some(rpm)
}

pub fn collect_hwmon_fans() -> Vec<FanSensorInfo> {
    let mut result = Vec::new();
    #[cfg(target_os = "linux")]
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            let chip = fs::read_to_string(path.join("name")).map(|name| name.trim().to_owned())
                .unwrap_or_else(|_| path.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let Ok(files) = fs::read_dir(&path) else { continue; };
            let mut inputs: Vec<_> = files.flatten().map(|entry| entry.path()).collect();
            inputs.sort();
            for input in inputs {
                let file = input.file_name().unwrap_or_default().to_string_lossy();
                if !file.starts_with("fan") || !file.ends_with("_input") { continue; }
                let Some(rpm) = fs::read_to_string(&input).ok().and_then(|value| parse_fan_rpm(&value)) else { continue; };
                let prefix = file.trim_end_matches("_input");
                let name = fs::read_to_string(path.join(format!("{prefix}_label"))).map(|name| name.trim().to_owned())
                    .ok().filter(|name| !name.is_empty()).unwrap_or_else(|| prefix.to_owned());
                result.push(FanSensorInfo { name, chip: chip.clone(), rpm });
            }
        }
    }
    result
}

#[cfg(test)]
mod fan_sensor_tests {
    #[test]
    fn accepts_reported_fan_rpm_and_rejects_invalid_values() {
        assert_eq!(super::parse_fan_rpm("0"), Some(0.0));
        assert_eq!(super::parse_fan_rpm("1450"), Some(1450.0));
        assert_eq!(super::parse_fan_rpm("NaN"), None);
        assert_eq!(super::parse_fan_rpm("-1"), None);
        assert_eq!(super::parse_fan_rpm("100001"), None);
    }
}
