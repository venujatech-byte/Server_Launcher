impl LauncherApp {
    // ═════════════════════════════════════════════════════════════════════════
    // SENSORS TAB: Right Main Area (Full Sensors & Hardware Monitor Viewer)
    // ═════════════════════════════════════════════════════════════════════════
    pub(in crate::app) fn render_sensors_right_panel(&mut self, ui: &mut Ui, host_id: Option<&str>) {
        let p = self.palette();
        let accent = self.sensors_accent_color(&p);

        let is_fetching = if let Some(hid) = host_id {
            self.remote_sensors_in_flight.lock().unwrap().contains(hid)
        } else {
            false
        };

        // Auto-refresh timer logic (asynchronous for SSH hosts, never blocking UI thread)
        let snap = if let Some(hid) = host_id {
            let last_fetch = self.remote_sensors_last_fetch.lock().unwrap().get(hid).copied();
            let failed = self.remote_sensors_errors.lock().unwrap().contains_key(hid);
            if remote_sensor_due(last_fetch.map(|time| time.elapsed()), self.sensors_refresh_interval, failed) && !is_fetching {
                if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == hid).cloned() {
                    self.trigger_remote_sensors_query(host);
                }
            }
            self.remote_sensors_snapshots.lock().unwrap().get(hid).cloned().unwrap_or_else(|| Arc::new(crate::sensors::SystemSensorsSnapshot::default()))
        } else {
            self.refresh_local_sensors_if_due(ui);
            Arc::clone(&self.sensors_snapshot)
        };
        if let Some(hid) = host_id {
            let needs_processes = matches!(self.sensors_subtab, SensorsSubTab::TopApps | SensorsSubTab::Ram);
            let needs_network = self.sensors_subtab == SensorsSubTab::TopApps && snap.process_network_supported;
            let needs_network_details = self.sensors_subtab == SensorsSubTab::Wifi;
            if snap.timestamp.is_some() && !is_fetching
                && ((needs_processes && !snap.processes_collected) || (needs_network && !snap.process_network_collected) || (needs_network_details && !snap.network_details_collected))
                && !self.remote_sensors_errors.lock().unwrap().contains_key(hid)
            {
                if let Some(host) = self.ssh_hosts.iter().find(|host| host.id == hid).cloned() {
                    self.trigger_remote_sensors_query(host);
                }
            }
        }
        // Reset telemetry histories when switching between local host and remote SSH targets
        if self.current_sensors_host.as_deref() != host_id {
            self.sensors_top_apps_selected_pid = None;
            self.current_sensors_host = host_id.map(str::to_owned);
            self.clear_sensor_telemetry_history();
            self.cpu_core_histories = (0..snap.cpu_core_usages.len())
                .map(|_| VecDeque::with_capacity(30)).collect();
        }
        if host_id.is_some() && snap.timestamp.is_none() {
            self.clear_sensor_telemetry_history();
        }

        // Keep overview histories near a 60-second window at the selected poll interval.
        let history_capacity = telemetry_capacity(self.sensors_refresh_interval);
        if snap.timestamp.is_some_and(|timestamp| self.last_telemetry_sample.is_none_or(|last| timestamp > last)) {
            self.last_telemetry_sample = snap.timestamp;
            if snap.cpu_usage_available {
                push_telemetry(&mut self.cpu_history, snap.cpu_global_usage, history_capacity);
                self.cpu_peak_usage = self.cpu_history.iter().copied().fold(0.0_f32, f32::max);
            }
            if snap.mem_total_bytes > 0 {
                push_telemetry(&mut self.ram_history, (snap.mem_usage_pct, reported_swap_usage(snap.swap_total_bytes, snap.swap_usage_pct).unwrap_or(f32::NAN)), history_capacity);
            } else {
                self.ram_history.clear();
            }

            if snap.total_disk_rates_available {
                push_telemetry(&mut self.disk_write_history, (snap.total_disk_write_rate_bps / 1_000_000.0) as f32, history_capacity);
                push_telemetry(&mut self.disk_read_history, (snap.total_disk_read_rate_bps / 1_000_000.0) as f32, history_capacity);
            } else {
                self.disk_write_history.clear();
                self.disk_read_history.clear();
            }

            for disk in &snap.physical_disks {
                if disk.disk_rates_available {
                    push_telemetry(self.per_disk_write_history.entry(disk.name.clone()).or_default(), (disk.write_rate_bps / 1_000_000.0) as f32, history_capacity);
                    push_telemetry(self.per_disk_read_history.entry(disk.name.clone()).or_default(), (disk.read_rate_bps / 1_000_000.0) as f32, history_capacity);
                } else {
                    self.per_disk_write_history.remove(&disk.name);
                    self.per_disk_read_history.remove(&disk.name);
                }
            }

            if snap.physical_disks.is_empty() {
                for disk in &snap.disks {
                    let name = disk.name.trim_start_matches("/dev/").to_string();
                    if disk.disk_rates_available {
                        push_telemetry(self.per_disk_write_history.entry(name.clone()).or_default(), (disk.write_rate_bps / 1_000_000.0) as f32, history_capacity);
                        push_telemetry(self.per_disk_read_history.entry(name).or_default(), (disk.read_rate_bps / 1_000_000.0) as f32, history_capacity);
                    } else {
                        self.per_disk_write_history.remove(&name);
                        self.per_disk_read_history.remove(&name);
                    }
                }
            }

            if snap.network_rates_available {
                push_telemetry(&mut self.net_tx_history, (snap.total_tx_rate_bps / 1_000_000.0) as f32, history_capacity);
                push_telemetry(&mut self.net_rx_history, (snap.total_rx_rate_bps / 1_000_000.0) as f32, history_capacity);
            } else {
                self.net_tx_history.clear();
                self.net_rx_history.clear();
            }

            self.net_peak_mb = self.net_tx_history.iter().chain(&self.net_rx_history)
                .copied().fold(0.0_f32, f32::max);

            let num_cores = snap.cpu_core_usages.len();
            if self.cpu_core_histories.len() != num_cores {
                self.cpu_core_histories = (0..num_cores)
                    .map(|_| VecDeque::with_capacity(30))
                    .collect();
            }
            for (history, value) in self.cpu_core_histories.iter_mut().zip(&snap.cpu_core_usages) {
                push_telemetry(history, value.filter(|value| value.is_finite()).unwrap_or(f32::NAN), history_capacity);
            }

        }

        let loading = snap.timestamp.is_none() && match host_id {
            Some(hid) => self.remote_sensors_in_flight.lock().unwrap().contains(hid),
            None => self.sensors_in_flight.load(std::sync::atomic::Ordering::Relaxed),
        };

        ui.vertical(|ui| {
            if loading && (!WINDOWS_EDITION || self.sensors_subtab != SensorsSubTab::Overview) {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(24.0).color(accent));
                    ui.label(RichText::new("Loading sensor readings…").size(12.0).color(p.text_muted));
                });
                return;
            }

            // Remote host error notification (if query failed)
            if let Some(hid) = host_id {
                if let Some(err_msg) = self.remote_sensors_errors.lock().unwrap().get(hid) {
                    ui.add_space(4.0);
                    Frame::none()
                        .fill(accent_with_alpha(accent, 25))
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(RichText::new(crate::lucide::ALERT_TRIANGLE).size(11.5).color(accent));
                                ui.label(RichText::new("Remote sensor query notice:").size(11.5).strong().color(p.text_primary));
                                ui.label(RichText::new(err_msg).size(11.0).color(p.text_secondary));
                            });
                        });
                }
            }

            ui.add_space(6.0);

            ui.add_space(4.0);

            match self.sensors_subtab {
                SensorsSubTab::Overview => self.render_sensors_overview_page(ui, &snap, host_id),
                SensorsSubTab::TopApps => self.render_sensors_top_apps_tab(ui, &snap, host_id),
                SensorsSubTab::Cpu => self.render_sensors_cpu_page(ui, &snap, host_id),
                SensorsSubTab::Ram => self.render_sensors_ram_page(ui, &snap, host_id),
                SensorsSubTab::Gpu => self.render_sensors_gpu_page(ui, &snap, host_id),
                SensorsSubTab::Storage => self.render_sensors_storage_page(ui, &snap, host_id),
                SensorsSubTab::Wifi => self.render_sensors_wifi_page(ui, &snap, host_id),
                SensorsSubTab::DataUsage => self.render_sensors_data_usage_page(ui, &snap, host_id),
                SensorsSubTab::Power => self.render_sensors_power_page(ui, &snap, host_id),
                SensorsSubTab::Bluetooth => self.render_sensors_bluetooth_page(ui, &snap, host_id),
                SensorsSubTab::Temperature => self.render_sensors_temperature_page(ui, &snap, host_id),
            }
        });
    }

    pub(in crate::app) fn clear_sensor_telemetry_history(&mut self) {
        self.last_telemetry_sample = None;
        self.cpu_history.clear();
        self.cpu_peak_usage = 0.0;
        self.ram_history.clear();
        self.disk_write_history.clear();
        self.disk_read_history.clear();
        self.per_disk_write_history.clear();
        self.per_disk_read_history.clear();
        self.net_tx_history.clear();
        self.net_rx_history.clear();
        self.net_peak_mb = 0.0;
        self.cpu_core_histories.clear();
    }
}
