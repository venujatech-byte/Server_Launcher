#[cfg(target_os = "linux")]
pub(crate) fn parse_proc_start_marker(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(all(test, target_os = "linux"))]
mod process_start_marker_tests {
    #[test]
    fn parses_process_name_with_spaces_and_parentheses() {
        let stat = format!("42 (worker ) task) S {} 123456 0", "0 ".repeat(18));
        assert_eq!(super::parse_proc_start_marker(&stat), Some(123456));
        assert_eq!(super::parse_proc_start_marker("42 (incomplete) S"), None);
    }
}

fn counter_rates(previous: Option<(u64, u64)>, current: (u64, u64), elapsed: f64) -> (f64, f64) {
    if !elapsed.is_finite() || elapsed <= 0.0 { return (0.0, 0.0); }
    match previous {
        Some((read, written)) => (
            current.0.saturating_sub(read) as f64 / elapsed,
            current.1.saturating_sub(written) as f64 / elapsed,
        ),
        None => (0.0, 0.0),
    }
}

fn process_cpu_sample_available(has_previous_sample: bool, usage: f32) -> bool {
    has_previous_sample && usage.is_finite()
}

fn process_rate_available(has_previous_sample: bool, elapsed_secs: f64) -> bool {
    has_previous_sample && elapsed_secs.is_finite() && elapsed_secs > 0.0
}

fn network_rate_sample_available(previous: Option<(u64, u64)>, current: (u64, u64)) -> bool {
    previous.is_some_and(|(rx, tx)| current.0 >= rx && current.1 >= tx)
}

#[cfg(test)]
mod process_disk_rate_tests {
    #[test]
    fn handles_first_sample_interval_and_counter_reset() {
        assert_eq!(super::counter_rates(None, (200, 400), 2.0), (0.0, 0.0));
        assert_eq!(super::counter_rates(Some((100, 200)), (300, 500), 2.0), (100.0, 150.0));
        assert_eq!(super::counter_rates(Some((300, 500)), (20, 600), 2.0), (0.0, 50.0));
        assert_eq!(super::counter_rates(Some((100, 200)), (300, 500), 0.0), (0.0, 0.0));
        assert!(!super::process_rate_available(false, 2.0));
        assert!(!super::process_rate_available(true, 0.0));
        assert!(super::process_rate_available(true, 2.0));
    }
}

#[cfg(test)]
mod process_cpu_sample_tests {
    #[test]
    fn first_and_invalid_process_cpu_samples_are_unavailable() {
        assert!(!super::process_cpu_sample_available(false, 0.0));
        assert!(super::process_cpu_sample_available(true, 0.0));
        assert!(!super::process_cpu_sample_available(true, f32::NAN));
    }
}

#[cfg(test)]
mod total_cpu_percent_tests {
    #[test]
    fn converts_sysinfo_core_sum_to_system_percent() {
        assert_eq!(super::normalize_total_cpu_percent(100.0, 4), Some(25.0));
        assert_eq!(super::normalize_total_cpu_percent(400.0, 4), Some(100.0));
        assert_eq!(super::normalize_total_cpu_percent(10.0, 0), None);
        assert_eq!(super::normalize_total_cpu_percent(f32::NAN, 4), None);
    }
}

#[cfg(test)]
mod network_rate_availability_tests {
    #[test]
    fn first_and_reset_counters_are_unavailable() {
        assert!(!super::network_rate_sample_available(None, (100, 200)));
        assert!(super::network_rate_sample_available(Some((100, 200)), (110, 230)));
        assert!(!super::network_rate_sample_available(Some((100, 200)), (10, 230)));
        assert!(!super::network_rate_sample_available(Some((100, 200)), (110, 20)));
    }
}

fn parse_cpu_usage(value: &serde_json::Value) -> Option<f32> {
    value.as_f64().filter(|value| value.is_finite() && (0.0..=100.0).contains(value)).map(|value| value as f32)
}

fn parse_process_cpu_usage(value: &serde_json::Value) -> Option<f32> {
    value.as_f64().filter(|value| value.is_finite() && *value >= 0.0 && *value <= f32::MAX as f64).map(|value| value as f32)
}

fn parse_cpu_core_usages(value: &serde_json::Value) -> Vec<Option<f32>> {
    value.as_array().into_iter().flatten().map(parse_cpu_usage).collect()
}

#[cfg(test)]
mod cpu_core_reading_tests {
    #[test]
    fn process_cpu_preserves_multicore_and_unavailable_values() {
        assert_eq!(super::parse_process_cpu_usage(&serde_json::json!(150.0)), Some(150.0));
        assert_eq!(super::parse_process_cpu_usage(&serde_json::json!(0.0)), Some(0.0));
        assert_eq!(super::parse_process_cpu_usage(&serde_json::Value::Null), None);
        assert_eq!(super::parse_process_cpu_usage(&serde_json::json!(-1.0)), None);
    }

    #[test]
    fn global_cpu_distinguishes_zero_from_unavailable() {
        assert_eq!(super::parse_cpu_usage(&serde_json::json!(0.0)), Some(0.0));
        assert_eq!(super::parse_cpu_usage(&serde_json::Value::Null), None);
        assert_eq!(super::parse_cpu_usage(&serde_json::json!(101.0)), None);
    }

    #[test]
    fn missing_core_data_is_not_replaced_by_global_usage() {
        assert!(super::parse_cpu_core_usages(&serde_json::Value::Null).is_empty());
        assert!(super::parse_cpu_core_usages(&serde_json::json!([])).is_empty());
        assert_eq!(super::parse_cpu_core_usages(&serde_json::json!([0.0, 42.5, 150.0])), vec![Some(0.0), Some(42.5), None]);
    }
}

#[cfg_attr(windows, allow(unused_mut))]
fn average_cpu_frequency(frequencies: &[u64]) -> u64 {
    let (sum, count) = frequencies.iter().filter(|value| **value > 0)
        .fold((0_u128, 0_u128), |(sum, count), value| (sum + *value as u128, count + 1));
    if count == 0 { 0 } else { (sum / count) as u64 }
}

#[cfg(any(target_os = "linux", test))]
fn linux_cpu_index(name: &str) -> Option<usize> {
    let suffix = name.strip_prefix("cpu")?;
    if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    suffix.parse().ok()
}

#[cfg(any(target_os = "linux", test))]
fn insert_cpu_frequency(frequencies: &mut Vec<u64>, index: usize, mhz: u64) {
    if mhz == 0 { return; }
    if frequencies.len() <= index { frequencies.resize(index + 1, 0); }
    if frequencies[index] == 0 { frequencies[index] = mhz; }
}

#[cfg(test)]
mod cpu_frequency_tests {
    #[test]
    fn processor_slots_and_average_ignore_missing_readings() {
        let mut frequencies = Vec::new();
        super::insert_cpu_frequency(&mut frequencies, 10, 3000);
        super::insert_cpu_frequency(&mut frequencies, 2, 2000);
        super::insert_cpu_frequency(&mut frequencies, 0, 1000);
        super::insert_cpu_frequency(&mut frequencies, 2, 9000);
        assert_eq!(frequencies[2], 2000);
        assert_eq!(frequencies[1], 0);
        assert_eq!(frequencies[10], 3000);
        assert_eq!(super::average_cpu_frequency(&frequencies), 2000);
        assert_eq!(super::average_cpu_frequency(&[0, 0]), 0);
        assert_eq!(super::linux_cpu_index("cpu10"), Some(10));
        assert_eq!(super::linux_cpu_index("cpu"), None);
        assert_eq!(super::linux_cpu_index("cpuidle"), None);
    }
}

#[cfg(test)]
mod rapl_power_tests {
    #[test]
    fn converts_energy_deltas_and_rejects_invalid_samples() {
        assert_eq!(super::rapl_power_watts(1_000_000, 3_000_000, 10_000_000, 2.0), Some(1.0));
        assert_eq!(super::rapl_power_watts(9_000_000, 1_000_000, 10_000_000, 2.0), Some(1.0));
        assert_eq!(super::rapl_power_watts(1, 1, 0, 1.0), None);
        assert_eq!(super::rapl_power_watts(1, 1, 10, 0.0), None);
        assert_eq!(super::rapl_power_watts(1, 10_000_001, 10, 1.0), None);
        assert_eq!(super::rapl_power_watts(0, 1_250_000_000, 2_000_000_000, 1.0), Some(1250.0));
        let previous = [("socket0".into(), (0, 10_000_000)), ("socket1".into(), (0, 10_000_000))].into();
        let current = [("socket0".into(), (2_000_000, 10_000_000)), ("socket1".into(), (4_000_000, 10_000_000))].into();
        assert_eq!(super::rapl_total_power_watts(&previous, &current, 2.0), Some(3.0));
        let partial = [("socket0".into(), (2_000_000, 10_000_000))].into();
        assert_eq!(super::rapl_total_power_watts(&previous, &partial, 2.0), None);
    }
}

#[cfg(test)]
mod package_power_tests {
    #[test]
    fn accepts_only_labeled_valid_package_power() {
        assert_eq!(super::parse_package_power("CPU Package", "3250000"), Some(3.25));
        assert_eq!(super::parse_package_power("package-0", "0"), Some(0.0));
        assert_eq!(super::parse_package_power("Core", "3250000"), None);
        assert_eq!(super::parse_package_power("", "3250000"), None);
        assert_eq!(super::parse_package_power("Package", "NaN"), None);
        assert_eq!(super::parse_package_power("Package", "-1"), None);
        assert_eq!(super::parse_package_power("Package", "1500000000"), Some(1500.0));
    }
}
