#[cfg(target_os = "linux")]
fn linux_micro_value(value: &str) -> Option<f32> {
    let scaled = value.trim().parse::<f64>().ok()? / 1_000_000.0;
    (scaled.is_finite() && scaled.abs() <= f32::MAX as f64).then_some(scaled as f32)
}

#[cfg(target_os = "linux")]
fn linux_charge_to_wh(charge_micro_ah: &str, voltage_v: f32) -> Option<f32> {
    let amp_hours = charge_micro_ah.trim().parse::<f64>().ok()? / 1_000_000.0;
    if !amp_hours.is_finite() || amp_hours < 0.0 || !voltage_v.is_finite() || voltage_v <= 0.0 { return None; }
    let watt_hours = amp_hours * voltage_v as f64;
    (watt_hours.is_finite() && watt_hours <= f32::MAX as f64).then_some(watt_hours as f32)
}

#[cfg(all(test, target_os = "linux"))]
mod linux_power_supply_value_tests {
    #[test]
    fn rejects_non_finite_and_unrepresentable_micro_unit_values() {
        assert_eq!(super::linux_micro_value("12000000"), Some(12.0));
        assert_eq!(super::linux_micro_value("-500000"), Some(-0.5));
        assert_eq!(super::linux_micro_value("NaN"), None);
        assert_eq!(super::linux_micro_value("inf"), None);
        assert_eq!(super::linux_micro_value("1e100"), None);
        assert_eq!(super::linux_micro_value("unknown"), None);
        assert_eq!(super::linux_micro_value("3250000"), Some(3.25));
        assert_eq!(super::linux_charge_to_wh("2500000", 12.0), Some(30.0));
        assert_eq!(super::linux_charge_to_wh("-1", 12.0), None);
        assert_eq!(super::linux_charge_to_wh("1e100", 12.0), None);
        assert_eq!(super::linux_charge_to_wh("1000000", f32::INFINITY), None);
    }
}

pub fn collect_power_supply() -> PowerSupplyInfo {
    #[cfg(target_os = "linux")]
    let ac_online;
    #[cfg(not(target_os = "linux"))]
    let ac_online = None;
    let mut batteries = Vec::new();

    #[cfg(target_os = "linux")]
    {
        let mut ac_states = Vec::new();
        let ps_dir = Path::new("/sys/class/power_supply");
        if ps_dir.exists() {
            if let Ok(entries) = fs::read_dir(ps_dir) {
                let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                paths.sort();

                for p in paths {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                    let type_str = fs::read_to_string(p.join("type")).unwrap_or_default().trim().to_lowercase();

                    if type_str == "mains" || type_str == "ac" || type_str == "adp" || (type_str != "battery" && name.to_lowercase().starts_with("ac")) {
                        let state = fs::read_to_string(p.join("online")).ok().and_then(|value| match value.trim() {
                            "1" => Some(true),
                            "0" => Some(false),
                            _ => None,
                        });
                        ac_states.push(state);
                    } else if type_str == "battery" || name.to_lowercase().starts_with("bat") {
                        let present = fs::read_to_string(p.join("present"))
                            .map(|s| s.trim() == "1")
                            .unwrap_or(true);
                        if !present {
                            continue;
                        }

                        let status = fs::read_to_string(p.join("status"))
                            .unwrap_or_else(|_| "Unknown".to_string())
                            .trim()
                            .to_string();

                        let capacity_pct = fs::read_to_string(p.join("capacity"))
                            .ok()
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .filter(|value| value.is_finite() && (0.0..=100.0).contains(value));

                        let voltage_volts = fs::read_to_string(p.join("voltage_now"))
                            .ok().and_then(|value| linux_micro_value(&value)).filter(|volts| *volts > 0.0);

                        let mut power_watts = fs::read_to_string(p.join("power_now"))
                            .ok().and_then(|value| linux_micro_value(&value));

                        if power_watts.is_none() {
                            if let (Some(v), Ok(c_str)) = (voltage_volts, fs::read_to_string(p.join("current_now"))) {
                                if let Some(amps) = linux_micro_value(&c_str) {
                                    let watts = amps * v;
                                    if watts.is_finite() { power_watts = Some(watts); }
                                }
                            }
                        }

                        let nominal_voltage = ["voltage_min_design", "voltage_design", "voltage_nominal"].iter()
                            .filter_map(|name| fs::read_to_string(p.join(name)).ok())
                            .filter_map(|value| linux_micro_value(&value))
                            .find(|value| *value > 0.0);
                        let mut energy_estimated = false;
                        let mut energy_wh = fs::read_to_string(p.join("energy_now"))
                            .ok().and_then(|value| linux_micro_value(&value)).filter(|value| *value >= 0.0);

                        if energy_wh.is_none() {
                            if let (Some(v), Ok(c_str)) = (nominal_voltage, fs::read_to_string(p.join("charge_now"))) {
                                if let Some(estimate) = linux_charge_to_wh(&c_str, v) {
                                    energy_wh = Some(estimate); energy_estimated = true;
                                }
                            }
                        }

                        let mut energy_full_wh = fs::read_to_string(p.join("energy_full"))
                            .ok().and_then(|value| linux_micro_value(&value)).filter(|value| *value >= 0.0);

                        if energy_full_wh.is_none() {
                            if let (Some(v), Ok(c_str)) = (nominal_voltage, fs::read_to_string(p.join("charge_full"))) {
                                if let Some(estimate) = linux_charge_to_wh(&c_str, v) {
                                    energy_full_wh = Some(estimate); energy_estimated = true;
                                }
                            }
                        }

                        let mut energy_design_wh = fs::read_to_string(p.join("energy_full_design"))
                            .ok().and_then(|value| linux_micro_value(&value)).filter(|value| *value >= 0.0);

                        if energy_design_wh.is_none() {
                            if let (Some(v), Ok(c_str)) = (nominal_voltage, fs::read_to_string(p.join("charge_full_design"))) {
                                if let Some(estimate) = linux_charge_to_wh(&c_str, v) {
                                    energy_design_wh = Some(estimate); energy_estimated = true;
                                }
                            }
                        }

                        let mut health_pct = if let (Some(full), Some(design)) = (energy_full_wh, energy_design_wh) {
                            if design > 0.0 {
                                let pct = (full / design) * 100.0;
                                pct.is_finite().then(|| pct.clamp(0.0, 100.0))
                            } else {
                                None
                            }
                        } else {
                            None
                        };

                        if health_pct.is_none() {
                            if let (Ok(cf), Ok(cd)) = (
                                fs::read_to_string(p.join("charge_full")),
                                fs::read_to_string(p.join("charge_full_design")),
                            ) {
                                if let (Some(cf_val), Some(cd_val)) = (linux_micro_value(&cf), linux_micro_value(&cd)) {
                                    if cf_val >= 0.0 && cd_val > 0.0 {
                                        let pct = (cf_val / cd_val) * 100.0;
                                        if pct.is_finite() { health_pct = Some(pct.clamp(0.0, 100.0)); }
                                    }
                                }
                            }
                        }

                        let cycle_count = fs::read_to_string(p.join("cycle_count"))
                            .ok()
                            .and_then(|s| s.trim().parse::<u32>().ok());

                        let technology = fs::read_to_string(p.join("technology"))
                            .unwrap_or_default()
                            .trim()
                            .to_string();

                        let model_name = fs::read_to_string(p.join("model_name"))
                            .unwrap_or_default()
                            .trim()
                            .to_string();

                        let manufacturer = fs::read_to_string(p.join("manufacturer"))
                            .unwrap_or_default()
                            .trim()
                            .to_string();

                        batteries.push(BatteryInfo {
                            device_id: name.clone(),
                            name,
                            present,
                            status,
                            capacity_pct,
                            power_watts,
                            voltage_volts,
                            energy_wh,
                            energy_full_wh,
                            energy_design_wh,
                            energy_estimated,
                            health_pct,
                            cycle_count,
                            technology,
                            model_name,
                            manufacturer,
                        });
                    }
                }
            }
        }
        ac_online = combine_ac_states(&ac_states);
    }

    let total_battery_pct = reported_battery_charge(&batteries);

    let total_power_watts = if batteries.is_empty() { None } else {
        batteries.iter().map(|battery| battery.power_watts).sum::<Option<f32>>().filter(|watts| watts.is_finite())
    };

    #[cfg(target_os = "linux")]
    let backlight_ratio = {
        let mut ratio = None;
        if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
            for entry in entries.flatten() {
                let path = entry.path();
                let actual = fs::read_to_string(path.join("actual_brightness"))
                    .or_else(|_| fs::read_to_string(path.join("brightness")));
                let max = fs::read_to_string(path.join("max_brightness"));
                if let (Ok(a_str), Ok(m_str)) = (actual, max) {
                    if let (Ok(a_val), Ok(m_val)) = (a_str.trim().parse::<f32>(), m_str.trim().parse::<f32>()) {
                        if m_val > 0.0 {
                            ratio = Some((a_val / m_val).clamp(0.0, 1.0));
                            break;
                        }
                    }
                }
            }
        }
        ratio
    };
    #[cfg(not(target_os = "linux"))]
    let backlight_ratio = None;

    let usb_power_watts = None;
    let kbd_lights_watts = None;

    #[cfg(target_os = "linux")]
    let charge_limit = if batteries.len() == 1 {
        fs::read_to_string(format!("/sys/class/power_supply/{}/charge_control_end_threshold", batteries[0].name))
            .ok().and_then(|s| s.trim().parse::<u32>().ok()).filter(|v| (1..=100).contains(v))
    } else { None };
    #[cfg(not(target_os = "linux"))]
    let charge_limit = None;

    PowerSupplyInfo {
        ac_online,
        batteries,
        total_battery_pct,
        total_power_watts,
        backlight_ratio,
        usb_power_watts,
        kbd_lights_watts,
        charge_limit,
    }
}
