impl LauncherApp {
    fn settings_remote_desktop(&mut self, ui: &mut Ui, palette: &crate::theme::ThemePalette) {
        let previous = self.remote_desktop_settings.clone();
        let saved_pins = self.require_legacy_settings_access().and_then(|()| {
            crate::remote_desktop::trust::saved_pins(&self.config_path, &self.ssh_hosts)
                .map_err(|_| "Could not read saved certificate fingerprints.".to_owned())
        });
        let mut remove_pin = None;
        settings_card(ui, palette,
            |ui| {
                panel_title(ui, palette, &format!("{} Remote desktop viewer", SettingsTab::RemoteDesktop.icon()));
                setting_row(
                    ui, palette, "Show remote update rates by default",
                    "Shows received update batches and texture uploads per second in viewer windows.",
                    |ui, label| { ui.checkbox(&mut self.remote_desktop_settings.show_live_fps, label); },
                );
                setting_row(ui, palette, "Share images by default over RDP",
                    "Applies when clipboard sync is enabled. Per-session overrides still apply; SSH clipboard bridges stay opt-in.",
                    |ui, label| { ui.checkbox(&mut self.remote_desktop_settings.clipboard_images, label); });
                setting_row(
                    ui, palette, "Use Right Ctrl host key (Linux/X11)",
                    "Right Ctrl + F fullscreen, + S screenshot, + R recording, + D disconnect, + K send keys.",
                    |ui, label| { ui.checkbox(&mut self.remote_desktop_settings.host_key_enabled, label); },
                );
                #[cfg(windows)]
                if WINDOWS_EDITION {
                    ui.checkbox(&mut self.remote_desktop_settings.send_windows_system_keys, "Send Windows system keys to remote session");
                    let key = &mut self.remote_desktop_settings.windows_capture_release_function_key;
                    panel_control(ui, palette, "Release capture with Ctrl+Alt+Shift", None, |ui| {
                        egui::ComboBox::from_id_salt("windows_capture_release")
                            .selected_text(format!("F{}", (*key).clamp(10, 12)))
                            .show_ui(ui, |ui| {
                                for function in 10..=12 {
                                    ui.selectable_value(key, function, format!("F{function}"));
                                }
                            });
                    });
                }
            });
        settings_card(ui, palette,
            |ui| {
                panel_title(ui, palette, "New connection profiles");
                panel_help(ui, palette, "These apply only when creating new host protocol profiles.");
                panel_control(ui, palette, "New RDP/VNC profile quality", None, |ui| {
                    egui::ComboBox::from_id_salt("remote_desktop_default_quality")
                        .selected_text(match self.remote_desktop_settings.default_quality {
                            crate::remote_desktop::profile::Quality::Auto => "Auto",
                            crate::remote_desktop::profile::Quality::Best => "Best",
                            crate::remote_desktop::profile::Quality::Good => "Good",
                            crate::remote_desktop::profile::Quality::Fast => "Fast",
                        })
                        .show_ui(ui, |ui| {
                            for (quality, label) in [
                                (crate::remote_desktop::profile::Quality::Auto, "Auto"),
                                (crate::remote_desktop::profile::Quality::Best, "Best"),
                                (crate::remote_desktop::profile::Quality::Good, "Good"),
                                (crate::remote_desktop::profile::Quality::Fast, "Fast"),
                            ] {
                                ui.selectable_value(
                                    &mut self.remote_desktop_settings.default_quality,
                                    quality,
                                    label,
                                );
                            }
                        });
                });
                panel_control(ui, palette, "New RDP/VNC profile clipboard", None, |ui| {
                    egui::ComboBox::from_id_salt("remote_desktop_default_clipboard")
                        .selected_text(match self.remote_desktop_settings.default_clipboard {
                            crate::remote_desktop::profile::Clipboard::Both => "Both directions",
                            crate::remote_desktop::profile::Clipboard::RemoteToLocal => "Remote to local",
                            crate::remote_desktop::profile::Clipboard::LocalToRemote => "Local to remote",
                            crate::remote_desktop::profile::Clipboard::Off => "Off",
                        })
                        .show_ui(ui, |ui| {
                            for (direction, label) in [
                                (crate::remote_desktop::profile::Clipboard::Both, "Both directions"),
                                (crate::remote_desktop::profile::Clipboard::RemoteToLocal, "Remote to local"),
                                (crate::remote_desktop::profile::Clipboard::LocalToRemote, "Local to remote"),
                                (crate::remote_desktop::profile::Clipboard::Off, "Off"),
                            ] {
                                ui.selectable_value(
                                    &mut self.remote_desktop_settings.default_clipboard,
                                    direction,
                                    label,
                                );
                            }
                        });
                });
                panel_control(ui, palette, "Clipboard image size limit", Some("Limits images sent or received through RDP clipboard sharing."), |ui| {
                    ui.add(egui::Slider::new(
                        &mut self.remote_desktop_settings.clipboard_image_limit_mb,
                        1..=64,
                    ).suffix(" MB"));
                });
                panel_control(ui, palette, "New viewer scaling", None, |ui| {
                    egui::ComboBox::from_id_salt("remote_desktop_default_scaling")
                        .selected_text(match self.remote_desktop_settings.default_scaling {
                            crate::remote_desktop::profile::Scaling::Fit => "Fit",
                            crate::remote_desktop::profile::Scaling::Native => "100%",
                            crate::remote_desktop::profile::Scaling::Fill => "Fill",
                        })
                        .show_ui(ui, |ui| {
                            for (scaling, label) in [
                                (crate::remote_desktop::profile::Scaling::Fit, "Fit"),
                                (crate::remote_desktop::profile::Scaling::Native, "100%"),
                                (crate::remote_desktop::profile::Scaling::Fill, "Fill"),
                            ] {
                                ui.selectable_value(
                                    &mut self.remote_desktop_settings.default_scaling,
                                    scaling,
                                    label,
                                );
                            }
                        });
                });
                ui.checkbox(
                    &mut self.remote_desktop_settings.default_auto_reconnect,
                    "Auto-reconnect new RDP/VNC profiles",
                );
            });
        settings_card(ui, palette,
            |ui| {
                panel_title(ui, palette, "RDP H.264 decoder");
                panel_help(ui, palette, "Select an official Cisco OpenH264 library. The loader checks supported release hashes; the app does not bundle the decoder.");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Choose Cisco OpenH264 library…").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            self.remote_desktop_settings.h264_library_path = Some(path);
                        }
                    }
                    if self.remote_desktop_settings.h264_library_path.is_some()
                        && ui.button("Clear").clicked()
                    {
                        self.remote_desktop_settings.h264_library_path = None;
                    }
                });
                ui.label(
                    RichText::new(self.remote_desktop_settings.h264_library_path.as_ref()
                        .map_or_else(|| "Not configured; RDP uses its other supported codecs.".to_owned(), |path| path.display().to_string()))
                        .size(10.5).monospace().color(palette.text_muted),
                );
            });
        settings_card(ui, palette,
            |ui| {
                panel_title(ui, palette, "Screenshots and recording");
                ui.checkbox(
                    &mut self.remote_desktop_settings.copy_screenshots_to_clipboard,
                    "Copy screenshots to the clipboard by default",
                );

                ui.add_space(8.0);
                ui.label(RichText::new("Screenshot folder").size(12.0).strong().color(palette.text_primary));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Choose folder…").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_folder() {
                            self.remote_desktop_settings.screenshot_folder = Some(path);
                        }
                    }
                    if self.remote_desktop_settings.screenshot_folder.is_some()
                        && ui.button("Use default").clicked()
                    {
                        self.remote_desktop_settings.screenshot_folder = None;
                    }
                });
                ui.label(
                    RichText::new(self.remote_desktop_settings.screenshot_folder.as_ref()
                        .map_or_else(|| "Default: Pictures/ServerLauncher".to_owned(), |path| path.display().to_string()))
                        .size(10.5).monospace().color(palette.text_muted),
                );
                ui.add_space(8.0);
                ui.label(RichText::new("Recording folder").size(12.0).strong().color(palette.text_primary));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Choose folder…").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_folder() {
                            self.remote_desktop_settings.recording_folder = Some(path);
                        }
                    }
                    if self.remote_desktop_settings.recording_folder.is_some()
                        && ui.button("Use default").clicked()
                    {
                        self.remote_desktop_settings.recording_folder = None;
                    }
                });
                ui.label(
                    RichText::new(self.remote_desktop_settings.recording_folder.as_ref()
                        .map_or_else(|| "Default: Pictures/ServerLauncher".to_owned(), |path| path.display().to_string()))
                        .size(10.5).monospace().color(palette.text_muted),
                );
                panel_control(ui, palette, "Recording frame rate", None, |ui| {
                    egui::ComboBox::from_id_salt("remote_recording_fps")
                        .selected_text(format!("{} FPS", self.remote_desktop_settings.recording_fps))
                        .show_ui(ui, |ui| {
                            for fps in [15, 24, 30, 60] {
                                ui.selectable_value(
                                    &mut self.remote_desktop_settings.recording_fps,
                                    fps,
                                    format!("{fps} FPS"),
                                );
                            }
                        });
                });
                panel_control(ui, palette, "Recording format", None, |ui| {
                    egui::ComboBox::from_id_salt("remote_recording_format")
                        .selected_text(match self.remote_desktop_settings.recording_format {
                            crate::config::RemoteRecordingFormat::Mp4 => "MP4 (H.264)",
                            crate::config::RemoteRecordingFormat::Webm => "WebM (VP9)",
                            crate::config::RemoteRecordingFormat::PngSequence => "PNG sequence",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.remote_desktop_settings.recording_format,
                                crate::config::RemoteRecordingFormat::Mp4,
                                "MP4 (H.264)",
                            );
                            ui.selectable_value(
                                &mut self.remote_desktop_settings.recording_format,
                                crate::config::RemoteRecordingFormat::Webm,
                                "WebM (VP9)",
                            );
                            ui.selectable_value(
                                &mut self.remote_desktop_settings.recording_format,
                                crate::config::RemoteRecordingFormat::PngSequence,
                                "PNG sequence",
                            );
                        });
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Choose FFmpeg executable…").clicked() {
                        if let Some(path) =
                            rfd::FileDialog::new().pick_file()
                        {
                            self.remote_desktop_settings.ffmpeg_path = Some(path);
                        }
                    }
                    if self.remote_desktop_settings.ffmpeg_path.is_some()
                        && ui.button("Use PATH").clicked()
                    {
                        self.remote_desktop_settings.ffmpeg_path = None;
                    }
                });
                ui.label(
                    RichText::new(
                        self.remote_desktop_settings
                            .ffmpeg_path
                            .as_ref()
                            .map_or_else(
                                || "Default: ffmpeg from PATH".to_owned(),
                                |path| path.display().to_string(),
                            ),
                    )
                    .size(10.5)
                    .monospace()
                    .color(palette.text_muted),
                );
            });
        settings_card(ui, palette,
            |ui| {
                panel_title(ui, palette, "Connection protection");
                setting_row(
                    ui, palette, "Warn before direct VNC connections to public or unknown hosts",
                    "Direct classic VNC does not encrypt screen updates or input. The warning offers an SSH tunnel before connecting.",
                    |ui, label| { ui.checkbox(&mut self.remote_desktop_settings.warn_unencrypted_vnc, label); },
                );
                ui.add_space(4.0);
                panel_title(ui, palette, "Trusted RDP certificates");
                match &saved_pins {
                    Ok(pins) if pins.is_empty() => {
                        ui.label(RichText::new("No saved certificate fingerprints.").size(10.5).color(palette.text_muted));
                    }
                    Ok(pins) => {
                        for (index, pin) in pins.iter().enumerate() {
                            Frame::none()
                                .fill(palette.bg_card)
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&pin.name).size(11.5).color(palette.text_primary));
                                            ui.add(egui::Label::new(RichText::new(&pin.fingerprint).size(9.5).monospace().color(palette.text_muted)).wrap());
                                        });
                                        if ui.button("Remove trust").clicked() {
                                            remove_pin = Some(index);
                                        }
                                    });
                                });
                        }
                    }
                    Err(error) => {
                        ui.label(RichText::new(error).size(10.5).color(palette.danger));
                    }
                }
            });
        if let (Some(index), Ok(pins)) = (remove_pin, saved_pins) {
            if let Some(pin) = pins.get(index) {
                if self.legacy_settings_action_allowed()
                    && crate::remote_desktop::trust::remove_saved_pin(&pin.path).is_err()
                {
                    self.import_status_msg = Some(("Could not remove the saved RDP certificate fingerprint.".into(), true, std::time::Instant::now()));
                }
            }
        }
        if previous != self.remote_desktop_settings {
            self.persist_config();
        }
    }
}
