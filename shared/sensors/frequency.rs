pub fn collect_cpu_frequencies_and_power() -> (Vec<u64>, Option<f32>, Option<f32>) {
    let mut freqs = Vec::new();
    let mut cpu_power_watts = None;
    let cpu_power_cap_watts;

    #[cfg(target_os = "linux")]
    {
        // Keep Linux CPU numbers as indices, even when a frequency file is absent.
        if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue; };
                let Some(index) = linux_cpu_index(name) else { continue; };
                let cpufreq = entry.path().join("cpufreq");
                let mhz = ["scaling_cur_freq", "cpuinfo_cur_freq"].iter()
                    .filter_map(|file| fs::read_to_string(cpufreq.join(file)).ok())
                    .filter_map(|value| value.trim().parse::<u64>().ok())
                    .map(|khz| khz / 1000).find(|mhz| *mhz > 0);
                if let Some(mhz) = mhz { insert_cpu_frequency(&mut freqs, index, mhz); }
            }
        }

        // Fill missing CPU slots from cpuinfo when it reports per-processor MHz.
        if let Ok(cpuinfo) = fs::read_to_string("/proc/cpuinfo") {
            let mut processor = None;
            for line in cpuinfo.lines() {
                let Some((key, value)) = line.split_once(':') else { continue; };
                match key.trim() {
                    "processor" => processor = value.trim().parse::<usize>().ok(),
                    "cpu MHz" => {
                        if let (Some(index), Ok(mhz)) = (processor, value.trim().parse::<f64>()) {
                            if mhz.is_finite() && mhz > 0.0 && mhz <= u64::MAX as f64 {
                                insert_cpu_frequency(&mut freqs, index, mhz as u64);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // 2. Read the reported long-term package power limit from the RAPL constraint.
        cpu_power_cap_watts = read_rapl_package_power_cap();

        // 3. Read power draw from hwmon if labeled CPU / coretemp / k10temp / rapl
        let hwmon_dir = Path::new("/sys/class/hwmon");
        if hwmon_dir.exists() {
            if let Ok(entries) = fs::read_dir(hwmon_dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    let name = fs::read_to_string(p.join("name")).unwrap_or_default().to_lowercase();
                    if name.contains("coretemp")
                        || name.contains("k10temp")
                        || name.contains("zenpower")
                        || name.contains("cpu")
                        || name.contains("rapl")
                        || name.contains("fam15h")
                    {
                        if let Ok(files) = fs::read_dir(&p) {
                            for f in files.flatten() {
                                let fname = f.file_name().to_string_lossy().to_string();
                                if fname.starts_with("power") && (fname.ends_with("_input") || fname.ends_with("_average")) {
                                    let Some(prefix) = fname.strip_suffix("_input").or_else(|| fname.strip_suffix("_average")) else { continue; };
                                    if let (Ok(label), Ok(value)) = (
                                        fs::read_to_string(p.join(format!("{prefix}_label"))),
                                        fs::read_to_string(f.path()),
                                    ) {
                                        if let Some(watts) = parse_package_power(&label, &value) {
                                            cpu_power_watts = Some(watts);
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if cpu_power_watts.is_some() {
                        break;
                    }
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    { cpu_power_cap_watts = None; }

    (freqs, cpu_power_watts, cpu_power_cap_watts)
}
