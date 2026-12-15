impl eframe::App for LauncherApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.palette().bg_header.to_normalized_gamma_f32()
    }


    #[cfg(target_os = "linux")]
    fn persist_egui_memory(&self) -> bool {
        self.settings_storage.is_legacy()
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "linux")]
        if let AppSettingsStorage::Protected(owner) = &mut self.settings_storage {
            self.desktop_sessions.serve_protected_direct(|binding, request, admission| {
                owner.serve_direct_rdp_review(binding, request, admission)
            });
        }
        #[cfg(target_os = "linux")]
        if self.cold_close_frame(ctx) {
            return;
        }
        #[cfg(debug_assertions)]
        frame_trace::sample(self, ctx);
        self.local_sudo_password.expire();
        self.remote_sudo_passwords.retain(|_, password| !password.is_empty());
        #[cfg(target_os = "linux")]
        crate::window_chrome::round_corners(ctx);
        let mut downloads_changed = self.apps_manager.poll_events(ctx);
        for state in self.remote_apps_managers.values_mut() {
            downloads_changed |= state.poll_events(ctx);
        }
        if downloads_changed {
            self.persist_config();
        }
        let refresh_hosts = ctx.data_mut(|data| data.remove_temp::<BTreeSet<String>>(egui::Id::new(REMOTE_LISTENER_REFRESH)));
        if let Some(refresh_hosts) = refresh_hosts {
            for host in self.ssh_hosts.iter().filter(|host| refresh_hosts.contains(&host.id)) {
                self.schedule_remote_scan(host, 1500, ctx.clone());
            }
        }
        self.apply_systemd_results();
        self.docker_page.retry_job_history(ctx);
        // Sync background sensors snapshot if newly available
        if let Ok(shared) = self.sensors_shared_snapshot.try_lock() {
            if shared.timestamp != self.sensors_snapshot.timestamp && shared.timestamp.is_some() {
                self.sensors_snapshot = Arc::clone(&shared);
            }
        }

        crate::updater::close_for_update(ctx);

        // ── Close Confirmation ──────────────────────────────────────────────
        let any_running = self.services.iter().any(|s| {
            s.state == ServiceState::Running || s.state == ServiceState::Starting || s.restart_at.is_some()
        });

        self.show_close_confirmation(ctx, any_running);
        self.sample_frame_processes(ctx, any_running);

        // GTK4 / System theme: live-follow desktop color scheme + accent changes
        if self.theme == ThemeMode::Gtk4 {
            let p = self.palette();
            if self.last_applied_palette.as_ref() != Some(&p) {
                ctx.set_visuals(p.egui_visuals());
                self.last_applied_palette = Some(p);
            }
        }

        let visible_ssh_host = (self.active_sidebar_tab == SidebarTab::Servers)
            .then(|| self.ssh_hosts.iter().find(|host| host.id == self.selected_machine))
            .flatten().map(|host| host.id.clone());
        let view_id = egui::Id::new("ssh_listener_view");
        let listener_dialog_open = ctx.data_mut(|data| {
            let previous = data.get_temp::<String>(view_id);
            if previous != visible_ssh_host {
                if let Some(previous) = previous {
                    let id = egui::Id::new(("ssh_listener_confirmation", previous));
                    data.remove::<(crate::remote::RemoteListener, bool)>(id);
                    data.remove::<bool>(id.with("focused"));
                }
                data.remove::<String>(view_id);
                if let Some(host_id) = &visible_ssh_host {
                    data.insert_temp(view_id, host_id.clone());
                }
            }
            visible_ssh_host.as_ref().is_some_and(|id| {
                data.get_temp::<(crate::remote::RemoteListener, bool)>(
                    egui::Id::new(("ssh_listener_confirmation", id))
                ).is_some()
            })
        });
        if !listener_dialog_open {
            self.handle_global_shortcuts(ctx);
        }
        let p = self.palette();

        // ═════════════════════════════════════════════════════════════════════
        // 0. CUSTOM TITLE BAR
        // ═════════════════════════════════════════════════════════════════════
        render_titlebar(ctx, "Server Launcher", &p);


        self.show_toolbar(ctx, &p, listener_dialog_open);

        self.logs_window.show(ctx, Some((launcher_titlebar, p.clone())));

        self.show_machine_rail(ctx, &p, listener_dialog_open);

        self.show_workspace(ctx, &p, listener_dialog_open);

        // ═════════════════════════════════════════════════════════════════════
        // MODALS
        // ═════════════════════════════════════════════════════════════════════
        if let Some(mut review) = self.dockerize_review.take() {
            #[cfg(target_os = "linux")]
            {
                self.cold_close.dockerize_used = true;
            }
            crate::docker::page::set_theme(ctx, &p);
            if review.render(ctx, &self.ssh_hosts, &mut self.docker_page) {
                self.dockerize_review = Some(review);
            } else if let Some(machine) = review.take_handoff_machine() {
                self.machine_sidebar_tabs
                    .insert(self.sidebar_tab_machine.clone(), self.active_sidebar_tab);
                self.machine_sidebar_tabs.insert(machine.clone(), SidebarTab::Docker);
                self.selected_machine = machine.clone();
                self.sidebar_tab_machine = machine;
                self.active_sidebar_tab = SidebarTab::Docker;
                ctx.request_repaint();
            }
        }

        self.show_server_editor_popup(ctx, &p);

        self.show_command_palette_popup(ctx, &p);

        if self.show_ssh_host_editor_popup(ctx, &p) {
            return;
        }

        self.show_script_editor_popup(ctx, &p);

        self.show_script_sudo_popup(ctx, &p);

        self.show_saved_command_popup(ctx, &p);

        self.show_service_creator_popup(ctx, &p);

        self.show_remote_server_start_popup(ctx, &p);

        self.show_remote_reboot_popup(ctx, &p);

        self.show_remote_shutdown_popup(ctx, &p);

        self.render_sensor_permission(ctx, &p);
        self.render_sudo_popup(ctx, &p);
        self.render_settings_modal(ctx, &p);
        #[cfg(target_os = "linux")]
        if self.closing_for_lock() {
            return;
        }
        self.render_proc_properties_modal(ctx, &p);
        self.render_proc_memory_maps_modal(ctx, &p);
        self.render_proc_open_files_modal(ctx, &p);
        self.render_proc_affinity_modal(ctx, &p);
        self.render_add_device_selector_modal(ctx);
        self.render_adb_add_modal(ctx);

        self.show_launcher_notification(ctx, &p);

        let is_scanning = self.scanner.is_scanning.lock().map(|s| *s).unwrap_or(false);
        {
            use crate::config::SshIdleMode;
            let focused = ctx.input(|input| input.focused && input.viewport().minimized != Some(true));
            let on_servers = matches!(self.active_sidebar_tab, SidebarTab::Servers);
            let now = Instant::now();
            for (host, activity) in self.remote_command_activity.lock().unwrap().iter_mut() {
                let inactive = match self.ssh_idle.mode {
                    SshIdleMode::PageOrWindowInactive => !focused || !on_servers || self.selected_machine != *host,
                    SshIdleMode::WindowInactive => !focused,
                    SshIdleMode::Never => false,
                };
                if inactive {
                    activity.inactive_since.get_or_insert(now);
                    activity.timeout = Some(std::time::Duration::from_secs(u64::from(self.ssh_idle.minutes.clamp(1, 120)) * 60));
                } else {
                    activity.inactive_since = None;
                    activity.timeout = None;
                }
            }
        }
        let has_remote_bg_work = {
            self.remote_connecting.lock().map(|s| !s.is_empty()).unwrap_or(false)
                || self.remote_scanning.lock().map(|s| !s.is_empty()).unwrap_or(false)
                || self.remote_services_in_flight.lock().map(|s| !s.is_empty()).unwrap_or(false)
                || self.systemd_actions_in_flight.lock().map(|s| !s.is_empty()).unwrap_or(false)
                || self.remote_sensors_in_flight.lock().map(|s| !s.is_empty()).unwrap_or(false)
        };
        if self.close_confirm_open {
            ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        } else if is_scanning || has_remote_bg_work {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        } else if self.active_sidebar_tab == SidebarTab::Apps
            && (self.apps_manager.loading
                || self.apps_manager.checking_updates
                || self.apps_manager.task_running)
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        } else if self.active_sidebar_tab == SidebarTab::Sensors && self.sensors_refresh_interval > 0 {
            // Repaint at 1-second intervals on Sensors tab so real-time waveforms and second-by-second telemetry scroll smoothly
            ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        } else if any_running {
            // When servers are running, align repaint with the 2.0s polling cycle
            ctx.request_repaint_after(std::time::Duration::from_millis(2000));
        } else {
            // When fully idle, repaint reactively on user interaction only (4s heartbeat)
            ctx.request_repaint_after(std::time::Duration::from_secs(4));
        }
    }
}
