use super::*;

impl LauncherApp {
    pub(super) fn merge_config(&mut self, mut incoming: ConfigFile, full: bool) -> Result<(usize, usize), String> {
        use crate::remote_desktop::credentials::{load, DesktopProtocol};
        use crate::ssh_credentials::binding;

        self.require_legacy_settings_access()?;

        let busy = "Stop affected services and scripts, close device sessions and restart before merging a previously used host.";
        if self.services.iter().any(|s| (s.is_active() || s.state == ServiceState::Stopping || s.restart_at.is_some())
            && incoming.servers.iter().any(|v| s.config.key == v.key))
            || incoming.scripts.iter().any(|s| self.script_executions.get(&s.id)
                .is_some_and(|e| e.status.try_lock().map_or(true, |v| *v == ScriptRunStatus::Running)))
            || (!incoming.adb_devices.is_empty() && (self.adb_mirror_active || !self.adb_scrcpy_children.is_empty()
                || !self.adb_tauri_opened.is_empty())) {
            return Err(busy.into());
        }

        let mut changed_hosts = Vec::new();
        for host in &mut incoming.ssh_hosts {
            let current = self.ssh_hosts.iter().find(|v| v.id == host.id);
            if !host.password.is_empty() {
                // An explicitly supplied password always needs its own fresh binding.
                host.credential_ref = None;
            } else if let Some(existing) = current.filter(|v| binding(v) == binding(host)
                && (host.credential_ref.is_none() || host.credential_ref == v.credential_ref)) {
                host.credential_ref.clone_from(&existing.credential_ref);
                host.password.clone_from(&existing.password);
            } else if let Some(reference) = &host.credential_ref {
                host.password = crate::ssh_credentials::load(reference, &binding(host))?;
            }
            if let Some(existing) = current {
                crate::remote_desktop::credentials::merge_profiles(existing, host);
            }
            if current == Some(&*host) { continue; }
            if current.is_some() {
                if self.selected_machine == host.id || self.remote_terminals.contains_key(&host.id)
                    || self.desktop_sessions.open_count(&host.id) > 0
                    || self.remote_host_lifetimes.try_lock().map_or(true, |m| m.contains_key(&host.id))
                    || self.remote_command_activity.try_lock().map_or(true, |m| m.get(&host.id).is_some_and(|a| a.count > 0)) {
                    return Err(busy.into());
                }
                changed_hosts.push(host.id.clone());
            }
            // An unavailable reference must not replace a usable desktop password.
            for protocol in DesktopProtocol::ALL { load(host, protocol)?; }
        }

        let mut cfg = self.build_config_snapshot(self.ssh_hosts.clone());
        fn merge<T>(current: &mut Vec<T>, incoming: Vec<T>, id: fn(&T) -> &str) -> (usize, usize) {
            let total = incoming.len();
            let before = current.len();
            for item in incoming {
                if let Some(entry) = current.iter_mut().find(|e| id(e) == id(&item)) {
                    *entry = item;
                } else {
                    current.push(item);
                }
            }
            let added = current.len() - before;
            (added, total - added)
        }
        let (mut added, mut updated) = merge(&mut cfg.servers, incoming.servers, |v| &v.key);
        if full {
            for key in incoming.server_tab_order {
                if !cfg.server_tab_order.contains(&key) { cfg.server_tab_order.push(key); }
            }
            for (new, changed) in [
                merge(&mut cfg.ssh_hosts, incoming.ssh_hosts, |v| &v.id),
                merge(&mut cfg.adb_devices, incoming.adb_devices, |v| &v.id),
                merge(&mut cfg.scripts, incoming.scripts, |v| &v.id),
                merge(&mut cfg.saved_commands, incoming.saved_commands, |v| &v.id),
            ] {
                added += new;
                updated += changed;
            }
            cfg.theme = incoming.theme.or(cfg.theme);
            cfg.accent_color = incoming.accent_color.or(cfg.accent_color);
            cfg.app_autostart = incoming.app_autostart;
            cfg.journal_refresh_interval = incoming.journal_refresh_interval.or(cfg.journal_refresh_interval);
            cfg.ssh_idle = incoming.ssh_idle;
            cfg.ssh_probe_timeouts = incoming.ssh_probe_timeouts;
        }

        self.save_candidate(&mut cfg)?;
        // The merge updates in place, then appends new keys; keep process handles.
        let mut servers = cfg.servers.into_iter();
        for (service, config) in self.services.iter_mut().zip(&mut servers) { service.config = config; }
        self.services.extend(servers.map(Service::new));
        self.ssh_hosts = cfg.ssh_hosts;
        for id in changed_hosts { self.invalidate_remote_host(&id); }
        if full {
            self.server_tab_order = cfg.server_tab_order;
            self.adb_devices = cfg.adb_devices;
            self.scripts = cfg.scripts;
            self.saved_commands = cfg.saved_commands;
            self.command_catalog_view = None;
            if let Some(id) = cfg.theme { self.theme = ThemeMode::from_id_str(&id); }
            if let Some(hex) = cfg.accent_color {
                self.settings_custom_hex_input = hex.clone();
                self.custom_accent_color = Some(hex);
            }
            self.app_autostart = cfg.app_autostart;
            if let Some(interval) = cfg.journal_refresh_interval { self.journal_refresh_interval = interval; }
            self.ssh_idle = cfg.ssh_idle;
            self.ssh_probe_timeouts = cfg.ssh_probe_timeouts;
        }
        Ok((added, updated))
    }
}
