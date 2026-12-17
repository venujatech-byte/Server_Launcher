#[cfg(windows)]
fn render_animated_power_estimate(
    ui: &mut Ui,
    snapshot: &crate::sensors::SystemSensorsSnapshot,
    accent: Color32,
    palette: &crate::theme::ThemePalette,
) {
    // This user-requested model is illustrative; it never enters measured sensor histories.
    let profile = crate::power::tdp_profile_from_nominal_or_cpu(
        snapshot.cpu_power_cap_watts,
        &snapshot.cpu_brand,
        snapshot.cpu_cores_physical.max(1),
    );
    let load = (snapshot.cpu_global_usage / 100.0).clamp(0.0, 1.0);
    let cpu = snapshot.cpu_power_watts.unwrap_or_else(|| {
        let idle = (profile.nominal_watts * 0.12).clamp(1.5, 20.0);
        idle + (profile.nominal_watts - idle) * (0.35 * load + 0.65 * load.powf(1.35))
    });
    let gpu: f32 = snapshot
        .gpus
        .iter()
        .map(|gpu| {
            gpu.power_watts.unwrap_or_else(|| {
                let limit = gpu.power_limit_watts.unwrap_or(15.0);
                limit * (0.08 + 0.92 * (gpu.load_pct.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0))
            })
        })
        .sum();
    let disk_mb = (snapshot.total_disk_read_rate_bps + snapshot.total_disk_write_rate_bps) as f32
        / 1_000_000.0;
    let storage = snapshot
        .physical_disks
        .iter()
        .filter_map(|disk| match disk.is_ssd {
            Some(true) => Some(0.5),
            Some(false) => Some(2.2),
            None => None,
        })
        .sum::<f32>()
        + (disk_mb * 0.04).clamp(0.0, 4.0);
    let memory_gb = snapshot.mem_total_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
    let motherboard = 1.0 + memory_gb / 8.0 * (0.35 + snapshot.mem_usage_pct / 100.0 * 0.55);
    let display = if snapshot.power.batteries.is_empty() {
        0.0
    } else {
        1.0 + snapshot.power.backlight_ratio.unwrap_or(0.4) * 2.8
    };
    let components = [
        ("CPU package", cpu),
        ("Graphics", gpu),
        ("Storage", storage),
        ("Motherboard & RAM", motherboard),
        ("Display", display),
        (
            "USB & peripherals",
            snapshot
                .power
                .usb_power_watts
                .map(|value| value.0)
                .unwrap_or(0.45),
        ),
        (
            "Keyboard & lights",
            snapshot.power.kbd_lights_watts.unwrap_or(0.25),
        ),
    ];
    let total = components.iter().map(|(_, watts)| watts).sum::<f32>();
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{total:.1} W")).size(25.0).strong());
        Frame::none().fill(accent.gamma_multiply(0.18)).rounding(Rounding::same(99.0))
            .inner_margin(egui::Margin::symmetric(8.0, 3.0)).show(ui, |ui| {
                ui.label(RichText::new("MODEL").size(10.0).strong().color(accent));
            });
    });
    ui.label(RichText::new("Illustrative chart · Component values are estimates.")
        .size(11.0).color(ui.visuals().weak_text_color()));
    draw_estimated_power_waveform(ui, 166.0, total, accent);
    ui.add_space(6.0);
    let icons = [crate::lucide::CPU, crate::lucide::MONITOR, crate::lucide::HARD_DRIVE];
    sensor_card_columns(ui, icons.len(), |ui, index| {
            let (name, watts) = components[index];
            let icon = icons[index];
            Frame::none().fill(palette.bg_subtle).stroke(Stroke::new(1.0_f32, palette.bg_button))
                .rounding(Rounding::same(9.0))
                .inner_margin(egui::Margin::symmetric(10.0, 8.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(38.0);
                    ui.horizontal(|ui| {
                        Frame::none().fill(palette.bg_button).rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::same(7.0)).show(ui, |ui| {
                                ui.label(RichText::new(icon).size(18.0).color(accent));
                            });
                        ui.vertical(|ui| {
                            ui.label(RichText::new(name).size(11.0).color(palette.text_secondary));
                            ui.label(RichText::new(format!("{watts:.1} W estimated")).size(12.0).strong());
                        });
                    });
                });
    });
}
