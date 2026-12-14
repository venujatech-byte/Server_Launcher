use super::*;

include!("../../../../shared/app/sensors/process_dialogs.rs");

include!("../../../../shared/app/sensors/top_apps_table.rs");

const SUPPORTS_FOREGROUND_GROUPS: bool = !cfg!(windows);
const TOOLBAR_BACKGROUND_GROUP: &str = if cfg!(windows) { "Processes" } else { "Other processes" };

impl LauncherApp {
    pub(in crate::app) fn render_sensors_top_apps_tab(
        &mut self,
        ui: &mut Ui,
        snap: &crate::sensors::SystemSensorsSnapshot,
        host_id: Option<&str>,
    ) {
        let local_windows = cfg!(windows) && host_id.is_none();

        let TopAppsInteraction {
            kill_target_pid,
            toggle_group_expand,
            select_target_pid,
            right_clicked_pid,
            mut proc_action,
        } = self.render_top_apps_table(ui, snap, host_id);

        // Global shortcuts for selected process when not typing into a search text field
        if let Some(sel_pid) = self.sensors_top_apps_selected_pid {
            let wants_keyboard = ui.ctx().wants_keyboard_input();
            if !wants_keyboard {
                let alt = ui.ctx().input(|i| i.modifiers.alt);
                let ctrl = ui.ctx().input(|i| i.modifiers.ctrl || i.modifiers.command);
                let sel_proc = snap.top_apps.iter().find(|p| p.pid == sel_pid);
                let sel_name = sel_proc
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| format!("PID {}", sel_pid));
                let sel_cpu = sel_proc
                    .filter(|p| p.cpu_usage_available)
                    .map(|p| p.cpu_usage)
                    .unwrap_or(f32::NAN);
                let sel_mem = sel_proc.map(|p| p.memory_bytes).unwrap_or(0);

                let windows_process_host = local_windows || snap.os_name.to_ascii_lowercase().contains("windows");
                if windows_process_host && ctrl && ui.ctx().input(|i| i.key_pressed(Key::T)) {
                    proc_action = Some(ProcAction::Terminate { pid: sel_pid });
                } else if windows_process_host && ctrl && ui.ctx().input(|i| i.key_pressed(Key::K))
                {
                    proc_action = Some(ProcAction::ForceStop { pid: sel_pid });
                } else if !windows_process_host
                    && alt
                    && ui.ctx().input(|i| i.key_pressed(Key::Enter))
                {
                    proc_action = Some(ProcAction::Properties {
                        pid: sel_pid,
                        name: sel_name,
                        cpu: sel_cpu,
                        mem: sel_mem,
                    });
                } else if !windows_process_host && ctrl && ui.ctx().input(|i| i.key_pressed(Key::M))
                {
                    proc_action = Some(ProcAction::MemoryMaps {
                        pid: sel_pid,
                        name: sel_name,
                    });
                } else if !windows_process_host && ctrl && ui.ctx().input(|i| i.key_pressed(Key::O))
                {
                    proc_action = Some(ProcAction::OpenFiles {
                        pid: sel_pid,
                        name: sel_name,
                    });
                } else if !windows_process_host && alt && ui.ctx().input(|i| i.key_pressed(Key::S))
                {
                    proc_action = Some(ProcAction::SetAffinity {
                        pid: sel_pid,
                        name: sel_name,
                    });
                } else if !windows_process_host && ctrl && ui.ctx().input(|i| i.key_pressed(Key::S))
                {
                    proc_action = Some(ProcAction::Stop { pid: sel_pid });
                } else if !windows_process_host && ctrl && ui.ctx().input(|i| i.key_pressed(Key::C))
                {
                    proc_action = Some(ProcAction::Resume { pid: sel_pid });
                } else if !windows_process_host && ctrl && ui.ctx().input(|i| i.key_pressed(Key::T))
                {
                    proc_action = Some(ProcAction::Terminate { pid: sel_pid });
                } else if !windows_process_host && ctrl && ui.ctx().input(|i| i.key_pressed(Key::K))
                {
                    proc_action = Some(ProcAction::ForceStop { pid: sel_pid });
                }
            }
        }

        // Apply state updates outside borrow closures
        if let Some(key) = toggle_group_expand {
            if self.sensors_top_apps_expanded_groups.contains(&key) {
                self.sensors_top_apps_expanded_groups.remove(&key);
            } else {
                self.sensors_top_apps_expanded_groups.insert(key);
            }
        }

        if let Some(pid) = right_clicked_pid {
            self.sensors_top_apps_selected_pid = Some(pid);
        } else if let Some(pid) = select_target_pid {
            if self.sensors_top_apps_selected_pid == Some(pid) {
                self.sensors_top_apps_selected_pid = None; // toggle deselect on left-click
            } else {
                self.sensors_top_apps_selected_pid = Some(pid);
            }
        }

        if right_clicked_pid.is_some() || select_target_pid.is_some() {
            self.sensors_top_apps_selected_start =
                self.sensors_top_apps_selected_pid.and_then(|pid| {
                    snap.top_apps
                        .iter()
                        .find(|process| process.pid == pid)
                        .and_then(|process| process.start_marker)
                });
        }

        if let Some(pid) = kill_target_pid {
            proc_action = Some(ProcAction::Terminate { pid });
        }

        if let Some(action) = proc_action {
            #[cfg(windows)]
            if host_id.is_none() {
                match action {
                    ProcAction::ForceStop { pid } => {
                        let start = snap.top_apps.iter().find(|process| process.pid == pid).and_then(|process| process.start_marker);
                        self.sensors_top_apps_status_msg = Some(match crate::procmgr::force_stop_windows_process(pid, start) {
                            Ok(()) => (format!("Stopped process {pid}"), false, Instant::now()),
                            Err(error) => (format!("Failed to stop process {pid}: {error}"), true, Instant::now()),
                        });
                    }
                    ProcAction::Terminate { pid } => {
                        let start = snap.top_apps.iter().find(|process| process.pid == pid).and_then(|process| process.start_marker);
                        self.sensors_top_apps_status_msg = Some(match crate::procmgr::graceful_stop_windows_process(pid, start) {
                            Ok(()) => (format!("Stop requested for process {pid}"), false, Instant::now()),
                            Err(error) => (format!("Failed to stop process {pid}: {error}"), true, Instant::now()),
                        });
                    }
                    _ => self.sensors_top_apps_status_msg = Some(("Linux process inspection, affinity, priority and pause actions are unavailable locally. Use Windows Task Manager.".into(), true, Instant::now())),
                }
                return;
            }
            match action {
                ProcAction::Properties {
                    pid,
                    name,
                    cpu,
                    mem,
                } => {
                    self.proc_properties_modal_open = true;
                    self.proc_properties_pid = pid;
                    self.proc_properties_name = name.clone();
                    self.proc_properties_data = None;
                    self.proc_properties_error = None;
                    self.proc_properties_loading = true;

                    if let Some(hid) = host_id {
                        if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == hid).cloned() {
                            let rx = self.proc_details_receiver.clone();
                            let ctx_clone = ui.ctx().clone();
                            std::thread::spawn(move || {
                                let res = crate::procmgr::fetch_remote_process_details(
                                    &host, pid, &name, cpu, mem,
                                );
                                *rx.lock().unwrap() = Some((pid, res));
                                ctx_clone.request_repaint();
                            });
                        } else {
                            self.proc_properties_loading = false;
                            self.proc_properties_error = Some("SSH Host not found".to_string());
                        }
                    } else {
                        let rx = self.proc_details_receiver.clone();
                        let ctx_clone = ui.ctx().clone();
                        let name_clone = name.clone();
                        std::thread::spawn(move || {
                            let details = crate::procmgr::fetch_local_process_details(
                                pid,
                                &name_clone,
                                cpu,
                                mem,
                            );
                            *rx.lock().unwrap() = Some((pid, Ok(details)));
                            ctx_clone.request_repaint();
                        });
                    }
                }
                ProcAction::MemoryMaps { pid, name } => {
                    self.proc_maps_modal_open = true;
                    self.proc_maps_pid = pid;
                    self.proc_maps_name = name;
                    self.proc_maps_data = None;
                    self.proc_maps_error = None;
                    self.proc_maps_search.clear();
                    self.proc_maps_loading = true;

                    if let Some(hid) = host_id {
                        if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == hid).cloned() {
                            let rx = self.proc_maps_receiver.clone();
                            let ctx_clone = ui.ctx().clone();
                            std::thread::spawn(move || {
                                let res = crate::procmgr::fetch_remote_memory_maps(&host, pid);
                                *rx.lock().unwrap() = Some((pid, res));
                                ctx_clone.request_repaint();
                            });
                        } else {
                            self.proc_maps_loading = false;
                            self.proc_maps_error = Some("SSH Host not found".to_string());
                        }
                    } else {
                        let rx = self.proc_maps_receiver.clone();
                        let ctx_clone = ui.ctx().clone();
                        std::thread::spawn(move || {
                            let res = crate::procmgr::fetch_local_memory_maps(pid);
                            *rx.lock().unwrap() = Some((pid, res));
                            ctx_clone.request_repaint();
                        });
                    }
                }
                ProcAction::OpenFiles { pid, name } => {
                    self.proc_open_files_modal_open = true;
                    self.proc_open_files_pid = pid;
                    self.proc_open_files_name = name;
                    self.proc_open_files_data = None;
                    self.proc_open_files_error = None;
                    self.proc_open_files_search.clear();
                    self.proc_open_files_loading = true;

                    if let Some(hid) = host_id {
                        if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == hid).cloned() {
                            let rx = self.proc_open_files_receiver.clone();
                            let ctx_clone = ui.ctx().clone();
                            std::thread::spawn(move || {
                                let res = crate::procmgr::fetch_remote_open_files(&host, pid);
                                *rx.lock().unwrap() = Some((pid, res));
                                ctx_clone.request_repaint();
                            });
                        } else {
                            self.proc_open_files_loading = false;
                            self.proc_open_files_error = Some("SSH Host not found".to_string());
                        }
                    } else {
                        let rx = self.proc_open_files_receiver.clone();
                        let ctx_clone = ui.ctx().clone();
                        std::thread::spawn(move || {
                            let res = crate::procmgr::fetch_local_open_files(pid);
                            *rx.lock().unwrap() = Some((pid, res));
                            ctx_clone.request_repaint();
                        });
                    }
                }
                ProcAction::SetPriority { pid, nice } => {
                    let expected_start = snap
                        .top_apps
                        .iter()
                        .find(|process| process.pid == pid)
                        .and_then(|process| process.start_marker);
                    if let Some(hid) = host_id {
                        if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == hid).cloned() {
                            let host_name = host.name.clone();
                            let results = self.remote_process_results.clone();
                            let ctx = ui.ctx().clone();
                            self.sensors_top_apps_status_msg = Some((
                                format!("Setting priority for PID {} on {}…", pid, host_name),
                                false,
                                Instant::now(),
                            ));
                            std::thread::spawn(move || {
                                let result = crate::procmgr::set_remote_priority(
                                    &host,
                                    pid,
                                    nice,
                                    expected_start,
                                );
                                let message = match result {
                                    Ok(()) => (
                                        format!(
                                            "Set priority (nice {}) for PID {} on {}",
                                            nice, pid, host_name
                                        ),
                                        false,
                                    ),
                                    Err(error) => (
                                        format!(
                                            "Failed to set priority for PID {} on {}: {}",
                                            pid, host_name, error
                                        ),
                                        true,
                                    ),
                                };
                                results.lock().unwrap().push_back(message);
                                ctx.request_repaint();
                            });
                        }
                    } else {
                        match crate::procmgr::set_local_priority(pid, nice, expected_start) {
                            Ok(_) => {
                                self.sensors_top_apps_status_msg = Some((
                                    format!("Set priority (nice {}) for PID {}", nice, pid),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                self.sensors_top_apps_status_msg = Some((
                                    format!("Failed to set priority: {}", e),
                                    true,
                                    Instant::now(),
                                ));
                            }
                        }
                    }
                }
                ProcAction::SetAffinity { pid, name } => {
                    let total_cores = snap.cpu_cores_logical.max(1);
                    self.proc_affinity_modal_open = true;
                    self.proc_affinity_pid = pid;
                    self.proc_affinity_start_marker = snap
                        .top_apps
                        .iter()
                        .find(|process| process.pid == pid)
                        .and_then(|process| process.start_marker);
                    self.proc_affinity_name = name;
                    self.proc_affinity_host_id = host_id.map(|s| s.to_string());
                    self.proc_affinity_total_cores = total_cores;
                    self.proc_affinity_cores = vec![true; total_cores];
                    self.proc_affinity_error = None;
                    self.proc_affinity_loading = true;

                    if let Some(hid) = host_id {
                        if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == hid).cloned() {
                            let rx = self.proc_affinity_receiver.clone();
                            let ctx_clone = ui.ctx().clone();
                            std::thread::spawn(move || {
                                let res = crate::procmgr::get_remote_affinity(&host, pid);
                                *rx.lock().unwrap() = Some((pid, res));
                                ctx_clone.request_repaint();
                            });
                        }
                    } else {
                        match crate::procmgr::get_local_affinity(pid) {
                            Ok(cores) => {
                                let mut mask = vec![false; total_cores];
                                for c in cores {
                                    if c < total_cores {
                                        mask[c] = true;
                                    }
                                }
                                if mask.iter().any(|&b| b) {
                                    self.proc_affinity_cores = mask;
                                }
                                self.proc_affinity_loading = false;
                            }
                            Err(e) => {
                                self.proc_affinity_error = Some(e);
                                self.proc_affinity_loading = false;
                            }
                        }
                    }
                }
                ProcAction::Stop { pid } => {
                    self.execute_proc_signal(
                        pid,
                        "STOP",
                        "Sent SIGSTOP to",
                        host_id,
                        snap.top_apps
                            .iter()
                            .find(|process| process.pid == pid)
                            .and_then(|process| process.start_marker),
                        ui.ctx(),
                    );
                }
                ProcAction::Resume { pid } => {
                    self.execute_proc_signal(
                        pid,
                        "CONT",
                        "Sent SIGCONT to",
                        host_id,
                        snap.top_apps
                            .iter()
                            .find(|process| process.pid == pid)
                            .and_then(|process| process.start_marker),
                        ui.ctx(),
                    );
                }
                ProcAction::Terminate { pid } => {
                    self.execute_proc_signal(
                        pid,
                        "TERM",
                        "Sent SIGTERM to",
                        host_id,
                        snap.top_apps
                            .iter()
                            .find(|process| process.pid == pid)
                            .and_then(|process| process.start_marker),
                        ui.ctx(),
                    );
                }
                ProcAction::ForceStop { pid } => {
                    self.execute_proc_signal(
                        pid,
                        "KILL",
                        "Sent SIGKILL to",
                        host_id,
                        snap.top_apps
                            .iter()
                            .find(|process| process.pid == pid)
                            .and_then(|process| process.start_marker),
                        ui.ctx(),
                    );
                }
            }
        }
    }
}

fn render_task_manager_link(app: &mut LauncherApp, ui: &mut Ui, host_id: Option<&str>) {
    let local_windows = cfg!(windows) && host_id.is_none();
    if local_windows && ui.small_button(crate::lucide::EXTERNAL_LINK)
        .hover_tip("Open Windows Task Manager").clicked()
    {
        if let Err(error) = std::process::Command::new("taskmgr.exe").spawn() {
            app.sensors_top_apps_status_msg = Some((
                format!("Could not open Task Manager: {error}"), true, Instant::now(),
            ));
        }
    }
}
