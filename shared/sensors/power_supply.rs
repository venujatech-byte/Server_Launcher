#[derive(Debug, Clone, Default)]
pub struct DisplayInfo {
    pub name: String,
    pub resolution: String,
    pub refresh_hz: f32,
    pub connector_type: String,
}

#[derive(Debug, Clone, Default)]
pub struct BatteryInfo {
    pub device_id: String,
    pub name: String,
    pub present: bool,
    pub status: String,
    pub capacity_pct: Option<f32>,
    pub power_watts: Option<f32>,
    pub voltage_volts: Option<f32>,
    pub energy_wh: Option<f32>,
    pub energy_full_wh: Option<f32>,
    pub energy_design_wh: Option<f32>,
    pub energy_estimated: bool,
    pub health_pct: Option<f32>,
    pub cycle_count: Option<u32>,
    pub technology: String,
    pub model_name: String,
    pub manufacturer: String,
}

fn reported_battery_charge(batteries: &[BatteryInfo]) -> Option<f32> {
    if batteries.len() == 1 {
        return batteries[0].capacity_pct.filter(|value| value.is_finite() && (0.0..=100.0).contains(value));
    }
    let mut weighted = 0.0_f64;
    let mut capacity = 0.0_f64;
    for battery in batteries {
        let percent = battery.capacity_pct.filter(|value| value.is_finite() && (0.0..=100.0).contains(value))? as f64;
        let full = battery.energy_full_wh.filter(|value| value.is_finite() && *value > 0.0)? as f64;
        weighted += percent * full;
        capacity += full;
    }
    (capacity > 0.0).then(|| (weighted / capacity) as f32)
}

#[derive(Debug, Clone, Default)]
pub struct PowerSupplyInfo {
    pub ac_online: Option<bool>,
    pub batteries: Vec<BatteryInfo>,
    pub total_battery_pct: Option<f32>,
    pub total_power_watts: Option<f32>,
    pub backlight_ratio: Option<f32>,
    pub usb_power_watts: Option<(f32, usize)>,
    pub kbd_lights_watts: Option<f32>,
    pub charge_limit: Option<u32>,
}
