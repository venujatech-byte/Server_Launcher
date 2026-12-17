fn all_batteries_have_status(batteries: &[crate::sensors::BatteryInfo], status: &str) -> bool {
    !batteries.is_empty() && batteries.iter().all(|battery| battery.status.trim().eq_ignore_ascii_case(status))
}

fn battery_identity(battery: &crate::sensors::BatteryInfo) -> &str {
    if battery.device_id.trim().is_empty() { &battery.name } else { &battery.device_id }
}

fn battery_device_key(batteries: &[crate::sensors::BatteryInfo], index: usize) -> String {
    let identity = battery_identity(&batteries[index]);
    if batteries.iter().filter(|item| battery_identity(item) == identity).count() > 1 {
        let ordinal = batteries[..index].iter().filter(|item| battery_identity(item) == identity).count() + 1;
        format!("{identity}\u{1f}{ordinal}")
    } else {
        identity.to_owned()
    }
}

fn battery_selector_label(batteries: &[crate::sensors::BatteryInfo], index: usize) -> String {
    let battery = &batteries[index];
    if batteries.iter().filter(|item| item.name == battery.name).count() > 1 {
        let ordinal = batteries[..index].iter().filter(|item| item.name == battery.name).count() + 1;
        format!("{} · {}", battery.name, ordinal)
    } else {
        battery.name.clone()
    }
}

fn battery_capacity_retention(battery: &crate::sensors::BatteryInfo) -> Option<f32> {
    battery.health_pct.filter(|value| value.is_finite() && (0.0..=100.0).contains(value)).or_else(|| {
        let full = battery.energy_full_wh?;
        let design = battery.energy_design_wh?;
        (full.is_finite() && design.is_finite() && full >= 0.0 && design > 0.0)
            .then(|| (full / design * 100.0).clamp(0.0, 100.0))
    })
}
