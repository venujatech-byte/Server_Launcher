#[allow(dead_code)]
impl LauncherApp {
    // ─────────────────────────────────────────────────────────────────────────
    // TAB 6: FIRMWARE UPDATES & FASTBOOT TOOLKIT
    // ─────────────────────────────────────────────────────────────────────────
    fn render_adb_firmware_tab(&mut self, ui: &mut Ui, adb_dev: &crate::config::AdbDeviceConfig) {
        let p = self.palette();
        let serial = adb_dev.serial.clone();

        ScrollArea::vertical()
            .id_salt("adb_firmware_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // Card 1: Reboot Target Actions
                Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0)).inner_margin(egui::Margin::symmetric(16.0, 14.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::lucide::POWER).size(14.0).color(p.accent));
                        ui.label(RichText::new("SYSTEM & RECOVERY REBOOT CONTROLS").size(11.0).monospace().strong().color(p.text_primary));
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let btn_norm = egui::Button::new(RichText::new("Reboot System").size(11.0).color(p.text_primary)).fill(p.bg_button).rounding(Rounding::same(6.0));
                        if ui.add(btn_norm).clicked() { let _ = crate::adb::reboot_device(&serial, "system"); }

                        let btn_rec = egui::Button::new(RichText::new("Reboot to Recovery (TWRP / Lineage)").size(11.0).color(Color32::from_rgb(56, 189, 248))).fill(p.bg_button).rounding(Rounding::same(6.0));
                        if ui.add(btn_rec).clicked() { let _ = crate::adb::reboot_device(&serial, "recovery"); }

                        let btn_bl = egui::Button::new(RichText::new("Reboot to Bootloader / Fastboot").size(11.0).color(Color32::from_rgb(245, 158, 11))).fill(p.bg_button).rounding(Rounding::same(6.0));
                        if ui.add(btn_bl).clicked() { let _ = crate::adb::reboot_device(&serial, "bootloader"); }

                        let btn_edl = egui::Button::new(RichText::new("Reboot to EDL Mode").size(11.0).color(Color32::from_rgb(239, 68, 68))).fill(p.bg_button).rounding(Rounding::same(6.0));
                        if ui.add(btn_edl).clicked() { let _ = crate::adb::reboot_device(&serial, "edl"); }
                    });
                });

                ui.add_space(10.0);

                // Card 2: OTA Sideload (Recovery Mode)
                Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0)).inner_margin(egui::Margin::symmetric(16.0, 14.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::lucide::DOWNLOAD).size(14.0).color(p.accent));
                        ui.label(RichText::new("OTA FIRMWARE SIDELOAD").size(11.0).monospace().strong().color(p.text_primary));
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new("Sideload an Android OTA update package, official firmware update, or custom ROM while device is in Recovery mode (`adb sideload update.zip`).")
                        .size(10.5).color(p.text_muted));
                    ui.add_space(8.0);

                    let btn_side = egui::Button::new(RichText::new("📦 Select Firmware ZIP & Sideload").size(11.5).strong().color(Color32::WHITE))
                        .fill(p.accent)
                        .rounding(Rounding::same(6.0));
                    if ui.add(btn_side).clicked() {
                        if let Some(zip_path) = crate::file_picker::FileDialog::new().add_filter("OTA Update Package (*.zip)", &["zip"]).pick_file() {
                            match crate::adb::sideload_ota(&serial, &zip_path) {
                                Ok(_) => self.adb_status_msg = Some(("Sideload completed".to_string(), false, Instant::now())),
                                Err(e) => self.adb_status_msg = Some((format!("Sideload error: {}", e), true, Instant::now())),
                            }
                        }
                    }
                });

                ui.add_space(10.0);

                // Card 3: Fastboot Partition Flashing & Diagnostics
                Frame::none().fill(p.bg_card).rounding(Rounding::same(12.0)).inner_margin(egui::Margin::symmetric(16.0, 14.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::lucide::ZAP).size(14.0).color(Color32::from_rgb(245, 158, 11)));
                        ui.label(RichText::new("FASTBOOT PARTITION FLASHER").size(11.0).monospace().strong().color(p.text_primary));
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new("Direct partition flashing via fastboot protocol. Make sure device is in bootloader/fastboot mode.")
                        .size(10.5).color(p.text_muted));
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Target Partition:").size(11.0).color(p.text_secondary));
                        egui::ComboBox::from_id_salt("fastboot_part_combo")
                            .selected_text(RichText::new(&self.adb_fastboot_partition).size(11.0).color(p.text_primary))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.adb_fastboot_partition, "boot".to_string(), "boot (Kernel/Ramdisk)");
                                ui.selectable_value(&mut self.adb_fastboot_partition, "recovery".to_string(), "recovery (TWRP/Custom)");
                                ui.selectable_value(&mut self.adb_fastboot_partition, "init_boot".to_string(), "init_boot (Android 13+)");
                                ui.selectable_value(&mut self.adb_fastboot_partition, "vbmeta".to_string(), "vbmeta (AVB Verification)");
                            });

                        let btn_flash = egui::Button::new(RichText::new("⚡ Select .img & Flash").size(11.0).strong().color(Color32::WHITE))
                            .fill(Color32::from_rgb(217, 119, 6))
                            .rounding(Rounding::same(6.0));
                        if ui.add(btn_flash).clicked() {
                            if let Some(img_path) = crate::file_picker::FileDialog::new().add_filter("Partition Image (*.img)", &["img"]).pick_file() {
                                match crate::adb::fastboot_flash(&self.adb_fastboot_partition, &img_path) {
                                    Ok(res) => self.adb_status_msg = Some((format!("Flashed: {}", res), false, Instant::now())),
                                    Err(e) => self.adb_status_msg = Some((format!("Flash error: {}", e), true, Instant::now())),
                                }
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // Bugreport button
                    let btn_bug = egui::Button::new(RichText::new(format!("{} Generate Android Bugreport (.zip)", crate::lucide::FILE_TEXT)).size(11.0).color(p.text_primary))
                        .fill(p.bg_button)
                        .rounding(Rounding::same(6.0));
                    if ui.add(btn_bug).clicked() {
                        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
                        let dest = PathBuf::from(home).join("Downloads/bugreport.zip");
                        match crate::adb::generate_bugreport(&serial, &dest) {
                            Ok(_) => self.adb_status_msg = Some((format!("Bugreport saved to {}", dest.display()), false, Instant::now())),
                            Err(e) => self.adb_status_msg = Some((format!("Bugreport failed: {}", e), true, Instant::now())),
                        }
                    }
                });
            });
    }
}
