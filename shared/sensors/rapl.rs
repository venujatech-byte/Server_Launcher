#[cfg(any(target_os = "linux", test))]
fn parse_package_power(label: &str, microwatts: &str) -> Option<f32> {
    let label = label.trim().to_ascii_lowercase();
    if !label.starts_with("package") && !label.starts_with("cpu package") { return None; }
    let watts = microwatts.trim().parse::<f64>().ok()? / 1_000_000.0;
    (watts.is_finite() && watts >= 0.0 && watts <= f32::MAX as f64).then_some(watts as f32)
}

#[cfg(target_os = "linux")]
fn rapl_package_zones() -> Vec<(PathBuf, String)> {
    let mut zones = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let Ok(controls) = fs::read_dir("/sys/class/powercap") else { return zones; };
    for control in controls.flatten() {
        let path = control.path();
        let candidates = std::iter::once(path.clone()).chain(
            fs::read_dir(&path).into_iter().flatten().flatten().map(|entry| entry.path())
        );
        for path in candidates {
            let Ok(name) = fs::read_to_string(path.join("name")) else { continue; };
            let name = name.trim().to_owned();
            let lower = name.to_ascii_lowercase();
            if lower.starts_with("package") || lower.starts_with("cpu package") {
                // A package can appear under both its controller and the class directory.
                if let Ok(path) = path.canonicalize() {
                    if seen.insert(path.clone()) {
                        zones.push((path, name));
                    }
                }
            }
        }
    }
    zones
}

#[cfg(target_os = "linux")]
fn read_rapl_package_energy() -> HashMap<String, (u64, u64)> {
    let mut packages = HashMap::new();
    for (path, _) in rapl_package_zones() {
        let energy = fs::read_to_string(path.join("energy_uj")).ok().and_then(|value| value.trim().parse().ok());
        let range = fs::read_to_string(path.join("max_energy_range_uj")).ok().and_then(|value| value.trim().parse().ok());
        let (Some(energy), Some(range)) = (energy, range) else { return HashMap::new(); };
        if range == 0 || energy > range { return HashMap::new(); }
        packages.insert(path.to_string_lossy().into_owned(), (energy, range));
    }
    packages
}

#[cfg(target_os = "linux")]
fn read_rapl_package_power_cap() -> Option<f32> {
    let mut caps = Vec::new();
    for (path, name) in rapl_package_zones() {
        if fs::read_to_string(path.join("enabled")).is_ok_and(|value| value.trim() == "0") { return None; }
        let limit = fs::read_dir(&path).ok()?.flatten().find_map(|entry| {
            let filename = entry.file_name();
            let index = filename.to_str()?.strip_prefix("constraint_")?.strip_suffix("_name")?;
            let kind = fs::read_to_string(entry.path()).ok()?;
            (kind.trim() == "long_term").then(|| path.join(format!("constraint_{index}_power_limit_uw")))
        })?;
        let value = fs::read_to_string(limit).ok()?;
        let Some(watts) = parse_package_power(&name, &value) else { return None; };
        caps.push(watts);
    }
    if caps.is_empty() { return None; }
    let total = caps.iter().map(|watts| *watts as f64).sum::<f64>();
    (total.is_finite() && total <= f32::MAX as f64).then_some(total as f32)
}

#[cfg(not(target_os = "linux"))]
fn read_rapl_package_power_cap() -> Option<f32> { None }

#[cfg(not(target_os = "linux"))]
fn read_rapl_package_energy() -> HashMap<String, (u64, u64)> { HashMap::new() }

fn rapl_power_watts(previous: u64, current: u64, range: u64, elapsed_secs: f64) -> Option<f32> {
    if range == 0 || previous > range || current > range || !elapsed_secs.is_finite() || elapsed_secs <= 0.0 { return None; }
    let delta = if current >= previous { current - previous } else { range - previous + current };
    let watts = delta as f64 / 1_000_000.0 / elapsed_secs;
    (watts.is_finite() && watts >= 0.0 && watts <= f32::MAX as f64).then_some(watts as f32)
}

fn rapl_total_power_watts(previous: &HashMap<String, (u64, u64)>, current: &HashMap<String, (u64, u64)>, elapsed_secs: f64) -> Option<f32> {
    if previous.is_empty() || previous.len() != current.len() { return None; }
    let total = current.iter().try_fold(0.0_f64, |total, (path, (energy, range))| {
        let (previous_energy, previous_range) = previous.get(path)?;
        Some(total + rapl_power_watts(*previous_energy, *energy, (*range).min(*previous_range), elapsed_secs)? as f64)
    })?;
    (total.is_finite() && total <= f32::MAX as f64).then_some(total as f32)
}
