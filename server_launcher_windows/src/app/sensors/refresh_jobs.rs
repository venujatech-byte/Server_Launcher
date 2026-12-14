impl LauncherApp {
    pub fn trigger_remote_sensors_query(&self, host: SshRemoteHost) {
        let Some(lifetime) = self.remote_host_lifetime(&host) else {
            return;
        };
        let hid = host.id.clone();
        {
            let mut in_flight = self.remote_sensors_in_flight.lock().unwrap();
            if in_flight.contains(&hid) {
                return;
            }
            in_flight.insert(hid.clone());
        }

        let snapshots_arc = self.remote_sensors_snapshots.clone();
        let include_processes = matches!(
            self.sensors_subtab,
            SensorsSubTab::TopApps | SensorsSubTab::Ram
        );
        let include_process_network = self.sensors_subtab == SensorsSubTab::TopApps;
        let include_network_details = self.sensors_subtab == SensorsSubTab::Wifi;
        let include_gpu_engines = self.sensors_subtab == SensorsSubTab::Gpu;
        let include_ram_modules = self.sensors_subtab == SensorsSubTab::Ram;
        let include_network_rates = matches!(
            self.sensors_subtab,
            SensorsSubTab::Overview | SensorsSubTab::Wifi | SensorsSubTab::DataUsage
        );
        let include_cpu_cores = self.sensors_subtab == SensorsSubTab::Cpu;
        let include_disk_rates = matches!(
            self.sensors_subtab,
            SensorsSubTab::Overview | SensorsSubTab::Storage
        );
        let include_thermals = !matches!(
            self.sensors_subtab,
            SensorsSubTab::TopApps
                | SensorsSubTab::Wifi
                | SensorsSubTab::DataUsage
                | SensorsSubTab::Bluetooth
        );
        let in_flight_arc = self.remote_sensors_in_flight.clone();
        let last_fetch_arc = self.remote_sensors_last_fetch.clone();
        let errors_arc = self.remote_sensors_errors.clone();
        let lifetimes_arc = self.remote_host_lifetimes.clone();

        std::thread::spawn(move || {
            let result = crate::sensors::query_remote_sensors(
                &host,
                include_processes,
                include_process_network,
                include_network_details,
                include_gpu_engines,
                include_ram_modules,
                include_network_rates,
                include_cpu_cores,
                include_disk_rates,
                include_thermals,
            );
            let lifetimes = lifetimes_arc.lock().unwrap();
            if !remote_host_lifetime_matches(&lifetimes, &hid, &lifetime) {
                return;
            }
            match result {
                Ok(snap) => {
                    snapshots_arc
                        .lock()
                        .unwrap()
                        .insert(hid.clone(), Arc::new(snap));
                    last_fetch_arc
                        .lock()
                        .unwrap()
                        .insert(hid.clone(), Instant::now());
                    errors_arc.lock().unwrap().remove(&hid);
                }
                Err(e) => {
                    errors_arc.lock().unwrap().insert(hid.clone(), e);
                    last_fetch_arc
                        .lock()
                        .unwrap()
                        .insert(hid.clone(), Instant::now());
                }
            }
            in_flight_arc.lock().unwrap().remove(&hid);
        });
    }

    fn trigger_remote_bluetooth_query(&self, host: SshRemoteHost, windows_host: bool) {
        let Some(lifetime) = self.remote_host_lifetime(&host) else {
            return;
        };
        let hid = host.id.clone();
        {
            let mut in_flight = self.remote_bluetooth_in_flight.lock().unwrap();
            if !in_flight.insert(hid.clone()) {
                return;
            }
        }
        let snapshots = self.remote_bluetooth_snapshots.clone();
        let in_flight = self.remote_bluetooth_in_flight.clone();
        let last_fetch = self.remote_bluetooth_last_fetch.clone();
        let lifetimes = self.remote_host_lifetimes.clone();
        std::thread::spawn(move || {
            let result = if windows_host {
                crate::bluetooth::query_remote_windows_bluetooth_status(&host)
            } else {
                crate::bluetooth::query_remote_bluetooth_status(&host)
            };
            let snapshot = result.unwrap_or_else(|error| {
                let mut snapshot = crate::bluetooth::BluetoothSnapshot::default();
                snapshot.status_msg = Some((error, false, Instant::now()));
                snapshot
            });
            let lifetimes = lifetimes.lock().unwrap();
            if !remote_host_lifetime_matches(&lifetimes, &hid, &lifetime) {
                return;
            }
            snapshots.lock().unwrap().insert(hid.clone(), snapshot);
            last_fetch
                .lock()
                .unwrap()
                .insert(hid.clone(), Instant::now());
            in_flight.lock().unwrap().remove(&hid);
        });
    }

    pub fn trigger_local_sensors_query(&self, include_top: bool, ctx: Option<egui::Context>) {
        if self
            .sensors_in_flight
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }

        let collector_arc = Arc::clone(&self.sensors_collector);
        let include_process_network = include_top && self.sensors_subtab == SensorsSubTab::TopApps;
        let in_flight_arc = Arc::clone(&self.sensors_in_flight);
        let shared_snap_arc = Arc::clone(&self.sensors_shared_snapshot);

        std::thread::spawn(move || {
            let snap = if let Ok(mut coll) = collector_arc.lock() {
                let mut snapshot = coll.collect_with_top_apps(include_top, include_process_network);
                coll.apply_protected_hardware(&mut snapshot);
                snapshot
            } else {
                crate::sensors::SystemSensorsSnapshot::default()
            };
            if let Ok(mut shared) = shared_snap_arc.lock() {
                *shared = Arc::new(snap);
            }
            in_flight_arc.store(false, std::sync::atomic::Ordering::SeqCst);
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }

    pub fn trigger_bluetooth_query(&mut self, ctx: Option<egui::Context>) {
        if self
            .bluetooth_in_flight
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }

        self.bluetooth_last_query = Instant::now();
        let snap_arc = Arc::clone(&self.bluetooth_snapshot);
        let in_flight_arc = Arc::clone(&self.bluetooth_in_flight);

        std::thread::spawn(move || {
            let snap = crate::bluetooth::query_bluetooth_status();
            if let Ok(mut lock) = snap_arc.lock() {
                let old_msg = lock.status_msg.clone();
                *lock = snap;
                if let Some((msg, is_err, time)) = old_msg {
                    if time.elapsed().as_secs() < 6 {
                        lock.status_msg = Some((msg, is_err, time));
                    }
                }
            }
            in_flight_arc.store(false, std::sync::atomic::Ordering::SeqCst);
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }

    pub fn trigger_wifi_query(&mut self, ctx: Option<egui::Context>) {
        if self
            .wifi_in_flight
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }

        self.wifi_last_query = Instant::now();
        let snap_arc = Arc::clone(&self.wifi_snapshot);
        let in_flight_arc = Arc::clone(&self.wifi_in_flight);
        let selected = self.wifi_selected_interface.clone();

        std::thread::spawn(move || {
            let snap = crate::wifi::query_wifi_status(selected.as_deref());
            if let Ok(mut lock) = snap_arc.lock() {
                *lock = snap;
            }
            in_flight_arc.store(false, std::sync::atomic::Ordering::SeqCst);
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }

    fn queue_wifi_action(&mut self, interface: Option<String>, ctx: egui::Context) {
        if self
            .wifi_action_in_flight
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        self.wifi_status_msg = Some((
            if interface.is_some() {
                "Requesting Wi-Fi scan…"
            } else {
                "Flushing DNS cache…"
            }
            .into(),
            false,
            Instant::now(),
        ));
        let in_flight = Arc::clone(&self.wifi_action_in_flight);
        let results = Arc::clone(&self.wifi_action_results);
        std::thread::spawn(move || {
            let refresh = interface.is_some();
            let result = if let Some(interface) = interface {
                crate::wifi::scan_wifi(&interface)
            } else {
                crate::wifi::flush_dns()
            };
            let (message, error) = match result {
                Ok(message) => (message, false),
                Err(error) => (error, true),
            };
            if let Ok(mut results) = results.lock() {
                results.push_back((message, error, refresh && !error));
            }
            in_flight.store(false, std::sync::atomic::Ordering::SeqCst);
            ctx.request_repaint();
        });
    }
}
