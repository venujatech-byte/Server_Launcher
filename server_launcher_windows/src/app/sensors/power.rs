use super::*;

impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // SENSORS PAGE: Power Dashboard
    // ─────────────────────────────────────────────────────────────────────────
    pub(in crate::app) fn render_sensors_power_page(
        &mut self,
        ui: &mut Ui,
        snap: &crate::sensors::SystemSensorsSnapshot,
        host_id: Option<&str>,
    ) {
        // An initial empty snapshot is still loading, not evidence that the host has no battery.
        if snap.timestamp.is_none() {
            if host_id.is_none() {
                self.trigger_local_sensors_query(false, Some(ui.ctx().clone()));
            }
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading power and battery data…");
            });
            return;
        }
        #[cfg(windows)]
        if host_id.is_none() {
            let p = self.palette();
            let accent = self.sensors_accent_color(&p);
            ScrollArea::vertical()
                .id_salt("windows_power_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::lucide::ZAP).size(16.0).color(accent));
                        ui.label(RichText::new("Power & battery").size(18.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let button = egui::Button::new(RichText::new(format!("{} Power settings", crate::lucide::EXTERNAL_LINK)).size(11.0))
                                .fill(p.bg_button).stroke(Stroke::NONE).rounding(Rounding::same(7.0))
                                .min_size(egui::vec2(0.0, 26.0));
                            if ui.add(button).clicked() {
                                let _ = std::process::Command::new("explorer.exe").arg("ms-settings:powersleep").spawn();
                            }
                        });
                    });
                    ui.add_space(8.0);

                    if snap.power.batteries.is_empty() {
                        let source = match snap.power.ac_online {
                            Some(true) => "Connected to AC power",
                            Some(false) => "AC power disconnected",
                            None => "Power source unavailable",
                        };
                        ui.label(RichText::new(source).size(12.0).color(p.text_secondary));
                    }
                    for (index, battery) in snap.power.batteries.iter().enumerate() {
                        let label = if snap.power.batteries.len() == 1 {
                            "Battery".to_owned()
                        } else {
                            format!("Battery {}", index + 1)
                        };
                        Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0))
                            .stroke(Stroke::new(1.0_f32, p.bg_button))
                            .inner_margin(egui::Margin::symmetric(16.0, 14.0)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let icon = if snap.power.ac_online == Some(true) {
                                        crate::lucide::BATTERY_CHARGING
                                    } else {
                                        crate::lucide::BATTERY
                                    };
                                    ui.add_sized([64.0, 48.0], egui::Label::new(RichText::new(icon)
                                        .size(36.0).color(accent)));
                                    ui.separator();
                                    let has_voltage = battery.voltage_volts.is_some();
                                    let reserve = if has_voltage { 132.0 } else { 0.0 };
                                    let details_width = (ui.available_width() - reserve).max(0.0);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(details_width, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                        ui.set_width(details_width);
                                        ui.label(RichText::new(label).size(13.0).strong()).hover_tip(&battery.name);
                                        ui.horizontal_wrapped(|ui| {
                                            if let Some(charge) = battery.capacity_pct {
                                                ui.label(RichText::new(format!("{charge:.0}%")).size(30.0).strong());
                                            }
                                            let status = if snap.power.ac_online == Some(true) {
                                                "AC connected"
                                            } else {
                                                &battery.status
                                            };
                                            Frame::none().fill(p.accent_subtle).rounding(Rounding::same(99.0))
                                                .inner_margin(egui::Margin::symmetric(8.0, 4.0)).show(ui, |ui| {
                                                    ui.label(RichText::new(format!("{} {status}", crate::lucide::PLUG))
                                                        .size(11.0).color(accent));
                                                });
                                        });
                                    });
                                    if let Some(voltage) = battery.voltage_volts {
                                        ui.separator();
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new("Design voltage").size(11.0).color(p.text_muted));
                                            ui.label(RichText::new(format!("{voltage:.2} V")).size(16.0).strong());
                                        });
                                    }
                                });
                                if let Some(charge) = battery.capacity_pct {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(72.0);
                                        ui.add(egui::ProgressBar::new(charge / 100.0)
                                            .desired_width(ui.available_width()).desired_height(8.0).fill(accent));
                                    });
                                }
                                let metrics: Vec<_> = [
                                    (if battery.energy_estimated { "Remaining energy (estimate)" } else { "Remaining energy" }, battery.energy_wh.map(|value| format!("{value:.1} Wh"))),
                                    ("Full-charge capacity", battery.energy_full_wh.map(|value| format!("{value:.1} Wh"))),
                                    ("Design capacity", battery.energy_design_wh.map(|value| format!("{value:.1} Wh"))),
                                    ("Capacity retained", battery_capacity_retention(battery).map(|value| format!("{value:.1}%"))),
                                ].into_iter().filter_map(|(label, value)| value.map(|value| (label, value))).collect();
                                if !metrics.is_empty() {
                                    ui.add_space(8.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for (label, value) in metrics {
                                            Frame::none().fill(p.bg_subtle).rounding(Rounding::same(7.0))
                                                .inner_margin(egui::Margin::symmetric(10.0, 6.0)).show(ui, |ui| {
                                                    ui.label(RichText::new(label).size(10.5).color(p.text_muted));
                                                    ui.label(RichText::new(value).size(13.0).strong());
                                                });
                                        }
                                    });
                                }
                            });
                        ui.add_space(8.0);
                    }
                    if snap.cpu_power_watts.is_some() || snap.gpus.iter().any(|gpu| gpu.power_watts.is_some()) {
                        Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0))
                            .inner_margin(egui::Margin::symmetric(16.0, 12.0)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("Measured component power").size(13.0).strong());
                                ui.horizontal_wrapped(|ui| {
                                    if let Some(watts) = snap.cpu_power_watts {
                                        ui.label(format!("CPU package  {watts:.1} W"));
                                    }
                                    for gpu in &snap.gpus {
                                        if let Some(watts) = gpu.power_watts {
                                            ui.label(format!("{}  {watts:.1} W", gpu.name));
                                        }
                                    }
                                });
                            });
                    }
                    ui.add_space(8.0);
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0))
                        .stroke(Stroke::new(1.0_f32, p.bg_button))
                        .inner_margin(egui::Margin::symmetric(16.0, 12.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::CollapsingHeader::new("Estimated system power")
                                .default_open(true)
                                .show_unindented(ui, |ui| {
                                    ui.separator();
                                    render_animated_power_estimate(ui, snap, accent, &p);
                                });
                        });
                    if !snap.windows_hardware_readings.is_empty() {
                        ui.add_space(8.0);
                        egui::CollapsingHeader::new("Hardware sensor readings").show(ui, |ui| {
                            for (name, unit, value) in &snap.windows_hardware_readings {
                                ui.label(format!("{name}  ·  {value:.2} {unit}"));
                            }
                        });
                    }
                });
            return;
        }

        let p = self.palette();
        let accent = self.sensors_accent_color(&p);
        let is_remote = host_id.is_some();

        ScrollArea::vertical()
            .id_salt("sensors_power_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                let battery_id = egui::Id::new(("power_selected_battery", host_id));
                let mut selected = ui.ctx().data(|data| data.get_temp::<String>(battery_id))
                    .filter(|name| snap.power.batteries.iter().any(|battery| &battery.name == name))
                    .or_else(|| snap.power.batteries.first().map(|battery| battery.name.clone()));
                if snap.power.batteries.len() > 1 {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Battery").size(11.0).color(p.text_muted));
                        egui::ComboBox::from_id_salt(("power_battery_selector", host_id))
                            .selected_text(selected.as_deref().unwrap_or("Battery"))
                            .width(180.0)
                            .show_ui(ui, |ui| {
                                for battery in &snap.power.batteries {
                                    ui.selectable_value(&mut selected, Some(battery.name.clone()), &battery.name);
                                }
                            });
                    });
                    ui.add_space(6.0);
                }
                if let Some(name) = &selected { ui.ctx().data_mut(|data| data.insert_temp(battery_id, name.clone())); }
                let bat = selected.as_ref().and_then(|name| snap.power.batteries.iter().find(|battery| &battery.name == name));
                let has_battery = bat.is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(crate::lucide::ZAP).size(17.0).color(accent));
                    let title = if is_remote {
                        format!("Power & battery · {}", self.host_display_name(host_id))
                    } else {
                        "Power & battery".to_string()
                    };
                    ui.label(RichText::new(title).size(18.0).strong().color(p.text_primary));
                });

                // Status message toast banner
                if let Some((ref msg, is_err, time)) = self.power_status_msg {
                    if time.elapsed().as_secs() < 6 {
                        ui.add_space(6.0);
                        let toast_col = if is_err { p.text_secondary } else { accent };
                        Frame::none()
                            .fill(toast_col.gamma_multiply(0.12))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let icon = if is_err { crate::lucide::ALERT_TRIANGLE } else { crate::lucide::CHECK };
                                    ui.label(RichText::new(icon).size(11.0).color(toast_col));
                                    ui.label(RichText::new(msg).size(9.0).monospace().strong().color(toast_col));
                                });
                            });
                    }
                }

                ui.add_space(8.0);

                let num_cores = snap.cpu_cores_physical.max(snap.cpu_cores_logical).max(1);
                let profile = if is_remote {
                    crate::power::tdp_profile_from_nominal_or_cpu(snap.cpu_power_cap_watts, &snap.cpu_brand, num_cores)
                } else {
                    self.cpu_tdp_profile
                };
                if let Some(battery) = bat {
                    Frame::none().fill(p.bg_card).stroke(Stroke::new(1.0_f32, p.bg_button))
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let ac_status = match snap.power.ac_online {
                                Some(true) => "AC connected",
                                Some(false) => "AC disconnected",
                                None => "AC status unavailable",
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(crate::lucide::BATTERY_CHARGING).size(32.0).color(accent));
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&battery.name).size(13.0).strong());
                                    let charge = battery.capacity_pct.map(|value| format!("{value:.0}%"))
                                        .unwrap_or_else(|| "Unavailable".into());
                                    ui.label(RichText::new(charge).size(28.0).strong());
                                });
                                Frame::none().fill(p.accent_subtle).rounding(Rounding::same(99.0))
                                    .inner_margin(egui::Margin::symmetric(8.0, 4.0)).show(ui, |ui| {
                                        ui.label(RichText::new(format!("{} {ac_status}", crate::lucide::PLUG))
                                            .size(11.0).color(accent));
                                    });
                            });
                            if let Some(charge) = battery.capacity_pct.filter(|value| value.is_finite()) {
                                ui.add_space(6.0);
                                ui.add(egui::ProgressBar::new(charge / 100.0)
                                    .desired_width(ui.available_width()).desired_height(8.0).fill(accent));
                            }
                            ui.add_space(8.0);
                            let metrics = [
                                ("State", battery.status.clone()),
                                ("Voltage", format!("{} V", reported_sensor_value(battery.voltage_volts, 2))),
                                ("Battery power", format!("{} W", reported_sensor_value(battery.power_watts, 1))),
                                (if battery.energy_estimated { "Remaining energy (est.)" } else { "Remaining energy" },
                                    format!("{} Wh", reported_sensor_value(battery.energy_wh, 1))),
                                ("Full-charge capacity", format!("{} Wh", reported_sensor_value(battery.energy_full_wh, 1))),
                                ("Design capacity", format!("{} Wh", reported_sensor_value(battery.energy_design_wh, 1))),
                                ("Capacity retained", format!("{}%", reported_sensor_value(battery_capacity_retention(battery), 1))),
                                ("Charge cycles", battery.cycle_count.map(|value| value.to_string()).unwrap_or_default()),
                                ("Chemistry", battery.technology.clone()),
                                ("Manufacturer", battery.manufacturer.clone()),
                                ("Model", battery.model_name.clone()),
                                ("CPU temperature", format!("{} °C", reported_sensor_value(snap.cpu_temp, 1))),
                            ];
                            ui.horizontal_wrapped(|ui| {
                                for (label, value) in metrics {
                                    Frame::none().fill(p.bg_subtle).rounding(Rounding::same(7.0))
                                        .inner_margin(egui::Margin::symmetric(9.0, 6.0)).show(ui, |ui| {
                                            ui.label(RichText::new(label).size(10.5).color(p.text_muted));
                                            ui.label(RichText::new(if value.trim().is_empty() { "Unavailable" } else { &value })
                                                .size(12.0).strong());
                                        });
                                }
                            });
                        });
                } else {
                    ui.label(RichText::new(match snap.power.ac_online {
                        Some(true) => "AC connected · No battery data reported",
                        Some(false) => "AC disconnected · No battery data reported",
                        None => "No battery data reported",
                    }).size(11.0).color(p.text_muted));
                }
                ui.add_space(8.0);

                if snap.cpu_power_watts.is_some() || snap.gpus.iter().any(|gpu| gpu.power_watts.is_some()) {
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("Measured component power").size(13.0).strong());
                            ui.horizontal_wrapped(|ui| {
                                if let Some(watts) = snap.cpu_power_watts {
                                    ui.label(format!("CPU package  {watts:.1} W"));
                                }
                                for gpu in &snap.gpus {
                                    if let Some(watts) = gpu.power_watts {
                                        ui.label(format!("{}  {watts:.1} W", gpu.name));
                                    }
                                }
                            });
                        });
                    ui.add_space(8.0);
                }

                let cpu_load = (snap.cpu_global_usage / 100.0).clamp(0.0, 1.0);
                let raw_cpu = snap.cpu_power_watts.unwrap_or_else(|| {
                    let idle = (profile.nominal_watts * 0.12).clamp(1.5, 20.0);
                    idle + (profile.nominal_watts - idle) * (0.35 * cpu_load + 0.65 * cpu_load.powf(1.35))
                });
                Frame::none()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.bg_button))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("Estimated system power").size(14.0).strong());
                        ui.separator();
                        // User-requested component power model; allocations are estimates.
                        let disk_mb_s = ((snap.total_disk_read_rate_bps + snap.total_disk_write_rate_bps) / (1024.0 * 1024.0)) as f32;
                        let net_mb_s = ((snap.total_rx_rate_bps + snap.total_tx_rate_bps) / (1024.0 * 1024.0)) as f32;
                        let mem_ratio = (snap.mem_usage_pct / 100.0).clamp(0.0, 1.0);

                        let is_discharging = all_batteries_have_status(&snap.power.batteries, "discharging");
                        let is_charging = all_batteries_have_status(&snap.power.batteries, "charging");

                        // GPU telemetry
                        let (raw_gpu, gpu_cap) = if !snap.gpus.is_empty() {
                            let mut total_g_w = 0.0_f32;
                            let mut total_g_cap = 0.0_f32;
                            for g in &snap.gpus {
                                let limit = g.power_limit_watts.unwrap_or(if is_remote { 75.0 } else { 35.0 });
                                let g_load = (g.load_pct.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0);
                                let w = g.power_watts.unwrap_or_else(|| {
                                    (limit * 0.08).max(0.5) + (limit * 0.92) * g_load
                                });
                                total_g_w += w;
                                total_g_cap += limit.max(w * 1.25);
                            }
                            (total_g_w, total_g_cap.max(total_g_w * 1.25))
                        } else {
                            let g_tdp = (profile.nominal_watts * 0.30).clamp(3.0, 35.0);
                            // CPU utilization is not a proxy for integrated-GPU activity.
                            let igpu_w = (g_tdp * 0.06).max(0.3);
                            (igpu_w, g_tdp)
                        };

                        // Storage subsystem
                        let (num_rotational, num_ssd) = {
                            let mut rot = 0;
                            let mut ssd = 0;
                            for d in &snap.physical_disks {
                                match d.is_ssd { Some(true) => ssd += 1, Some(false) => rot += 1, None => {} }
                            }
                            (rot, ssd)
                        };
                        let raw_storage = (num_rotational as f32 * 2.2 + num_ssd as f32 * 0.5 + (disk_mb_s * 0.04).clamp(0.0, 4.0)).clamp(0.0, 50.0);
                        let storage_cap = (num_rotational as f32 * 7.0 + num_ssd as f32 * 3.5).max(raw_storage).clamp(0.1, 60.0);

                        // Motherboard chipset & memory
                        let mem_gb = (snap.mem_total_bytes as f32 / (1024.0 * 1024.0 * 1024.0)).max(4.0);
                        let ram_draw = (mem_gb / 8.0) * (0.35 + mem_ratio * 0.55);
                        let chipset_draw = if has_battery { 1.0 } else if num_cores >= 16 { 5.0 } else { 2.2 };
                        let raw_mb = (chipset_draw + ram_draw).clamp(1.2, 35.0);
                        let mb_cap = (chipset_draw * 2.0 + (mem_gb / 8.0) * 1.8).clamp(6.0, 40.0);

                        // Network PHY & bus
                        let raw_net = (0.4 + (net_mb_s * 0.06)).clamp(0.4, 20.0);
                        let net_cap = 15.0_f32;

                        // USB & Peripherals
                        let (base_usb_w, usb_device_count) = snap.power.usb_power_watts.unwrap_or((0.45, 0));
                        let usb_cap = (usb_device_count as f32 * 4.5 + 5.0).clamp(8.0, 30.0);

                        // CPU cap
                        let cpu_cap = profile.turbo_pl2_watts.max(raw_cpu * 1.25);

                        let (watts_val, components): (f32, Vec<(&'static str, f32, f32)>) = if has_battery {
                            let br = snap.power.backlight_ratio.unwrap_or(0.40);
                            let raw_display = 1.0 + br * 2.8;
                            let disp_cap = 6.0_f32;
                            let raw_kbd_lights = snap.power.kbd_lights_watts.unwrap_or(0.25);
                            let kbd_cap = 4.0_f32;

                            let bat_power = snap.power.total_power_watts.filter(|&w| w > 0.1);

                            let (final_watts, c_cpu, c_gpu, c_disp, c_storage, c_usb, c_kbd_lights, c_mb) = if is_discharging && bat_power.is_some() {
                                let total = bat_power.unwrap();
                                let base_internal = raw_cpu + raw_gpu + raw_display + raw_storage + raw_kbd_lights + raw_mb + base_usb_w;
                                let c_usb_raw = if total > base_internal {
                                    base_usb_w.max(total - base_internal)
                                } else {
                                    base_usb_w
                                };
                                let non_cpu_sum = (raw_display + raw_storage + c_usb_raw + raw_kbd_lights + raw_mb).max(0.1);
                                let target_non_cpu = (total - raw_cpu - raw_gpu).max(0.1);
                                let scale = (target_non_cpu / non_cpu_sum).clamp(0.4, 1.8);

                                (
                                    total,
                                    raw_cpu,
                                    raw_gpu,
                                    raw_display * scale,
                                    raw_storage * scale,
                                    c_usb_raw * scale,
                                    raw_kbd_lights * scale,
                                    raw_mb * scale,
                                )
                            } else if is_charging && bat_power.is_some() {
                                let sys_draw = raw_cpu + raw_gpu + raw_display + raw_storage + base_usb_w + raw_kbd_lights + raw_mb;
                                let total = sys_draw + bat_power.unwrap();
                                (total, raw_cpu, raw_gpu, raw_display, raw_storage, base_usb_w, raw_kbd_lights, raw_mb)
                            } else {
                                let total = (raw_cpu + raw_gpu + raw_display + raw_storage + base_usb_w + raw_kbd_lights + raw_mb).max(2.5);
                                (total, raw_cpu, raw_gpu, raw_display, raw_storage, base_usb_w, raw_kbd_lights, raw_mb)
                            };

                            let mut comps = vec![
                                ("CPU Package (PL0/1)", c_cpu, cpu_cap),
                            ];
                            if !snap.gpus.is_empty() {
                                comps.push(("Graphics Subsystem (GPU)", c_gpu, gpu_cap));
                            } else {
                                comps.push(("Integrated GPU (iGPU)", c_gpu, gpu_cap));
                            }
                            comps.push(("eDP Panel & Backlight", c_disp, disp_cap));
                            comps.push(("Drives & Storage (HDD/NVMe)", c_storage, storage_cap));
                            comps.push(("USB Ports & Peripherals", c_usb, usb_cap));
                            comps.push(("Keyboard & System Lights", c_kbd_lights, kbd_cap));
                            comps.push(("Motherboard Logic & RAM", c_mb, mb_cap));

                            (final_watts, comps)
                        } else {
                            let total = raw_cpu + (if !snap.gpus.is_empty() { raw_gpu } else { 0.0 }) + raw_storage + raw_net + raw_mb + base_usb_w;

                            let mut comps = vec![
                                ("CPU Package & Cores", raw_cpu, cpu_cap),
                            ];
                            if !snap.gpus.is_empty() {
                                comps.push(("Graphics Subsystem (GPU)", raw_gpu, gpu_cap));
                            }
                            comps.push(("Storage Subsystem (HDD/NVMe)", raw_storage, storage_cap));
                            comps.push(("Network PHY & Interface", raw_net, net_cap));
                            comps.push(("Motherboard Logic & RAM", raw_mb, mb_cap));
                            comps.push(("USB & System Peripherals", base_usb_w, usb_cap));

                            (total, comps)
                        };

                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{watts_val:.1} W")).size(27.0).strong());
                            Frame::none().fill(p.accent_subtle).rounding(Rounding::same(99.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 4.0)).show(ui, |ui| {
                                    ui.label(RichText::new("MODEL").size(10.0).strong().color(accent));
                                });
                        });
                        ui.label(RichText::new("Illustrative chart · Component values are estimates.")
                            .size(11.0).color(p.text_muted));
                        draw_estimated_power_waveform(ui, 166.0, watts_val, accent);
                        ui.add_space(8.0);
                        let width = ui.available_width();
                        let columns = if width >= 640.0 { 3 } else if width >= 420.0 { 2 } else { 1 };
                        let tile_width = (width - (columns - 1) as f32 * 8.0) / columns as f32;
                        egui::Grid::new("power_component_estimates").num_columns(columns)
                            .spacing([8.0, 8.0]).show(ui, |ui| {
                                for (index, &(name, watts, cap)) in components.iter().enumerate() {
                                    Frame::none().fill(p.bg_subtle).stroke(Stroke::new(1.0_f32, p.bg_button))
                                        .rounding(Rounding::same(8.0))
                                        .inner_margin(egui::Margin::symmetric(10.0, 8.0)).show(ui, |ui| {
                                            let content_width = (tile_width - 22.0).max(0.0);
                                            ui.set_width(content_width);
                                            ui.label(RichText::new(name).size(11.0).color(p.text_secondary));
                                            ui.label(RichText::new(format!("{watts:.1} W estimated")).size(13.0).strong());
                                            if cap.is_finite() && cap > 0.0 && watts.is_finite() {
                                                ui.add(egui::ProgressBar::new((watts / cap).clamp(0.0, 1.0))
                                                    .desired_width(content_width).desired_height(4.0).fill(accent));
                                            }
                                        });
                                    if (index + 1) % columns == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });

                ui.add_space(8.0);

                if has_battery {
                    Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 12.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("BATTERY CHARGE LIMIT").size(10.0).monospace().strong().color(p.text_secondary));
                            ui.add_space(6.0);
                            if snap.power.batteries.len() != 1 {
                                ui.label(RichText::new("Charge control is unavailable for multiple batteries.").size(11.0).color(p.text_muted));
                            } else if let Some(limit) = snap.power.charge_limit {
                                let battery = &snap.power.batteries[0].name;
                                ui.label(RichText::new(format!("{} · Current limit: {}%", battery, limit)).size(11.0).color(p.text_secondary));
                                ui.horizontal(|ui| {
                                    ui.add(egui::Slider::new(&mut self.power_ceiling, 1.0..=100.0).integer().suffix("%"));
                                    if ui.button("Apply limit").clicked() {
                                        let host = host_id.and_then(|id| self.ssh_hosts.iter().find(|h| h.id == id)).cloned();
                                        if host_id.is_none() || host.is_some() {
                                            self.power_status_msg = Some(("Applying charge limit…".into(), false, Instant::now()));
                                            self.queue_systemd_action(PendingSudoAction::SetChargeLimit { battery: battery.clone(), limit: self.power_ceiling as u32 }, host.as_ref(), None);
                                        } else {
                                            self.power_status_msg = Some(("Selected host is unavailable".into(), true, Instant::now()));
                                        }
                                    }
                                });
                            } else {
                                ui.label(RichText::new("Charge-limit control is not reported by this battery.").size(11.0).color(p.text_muted));
                            }
                            ui.add_space(6.0);
                            ui.label(RichText::new("Rapid charging and USB standby controls are unavailable pending hardware support checks.").size(10.0).color(p.text_muted));
                        });
                }

                ui.add_space(10.0);
            });
    }
}
