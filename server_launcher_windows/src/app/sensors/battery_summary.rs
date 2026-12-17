fn all_batteries_have_status(batteries: &[crate::sensors::BatteryInfo], status: &str) -> bool {
    !batteries.is_empty()
        && batteries
            .iter()
            .all(|battery| battery.status.trim().eq_ignore_ascii_case(status))
}

fn battery_capacity_retention(battery: &crate::sensors::BatteryInfo) -> Option<f32> {
    battery
        .health_pct
        .filter(|value| value.is_finite() && (0.0..=100.0).contains(value))
        .or_else(|| {
            let full = battery.energy_full_wh?;
            let design = battery.energy_design_wh?;
            (full.is_finite() && design.is_finite() && full >= 0.0 && design > 0.0)
                .then(|| (full / design * 100.0).clamp(0.0, 100.0))
        })
}
