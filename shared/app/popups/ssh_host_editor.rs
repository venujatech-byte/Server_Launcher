impl LauncherApp {
    fn show_ssh_host_editor_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) -> bool {
        let request = self.desktop_sessions.take_edit_request();
        let legacy = match self.legacy_settings_mode() {
            Ok(mode) => mode,
            Err(error) if self.ssh_host_modal.open || request.is_some() => {
                #[cfg(target_os = "linux")]
                self.saved_password_reveal.close();
                self.ssh_host_modal = Default::default();
                self.import_status_msg = Some((error, true, Instant::now()));
                ctx.request_repaint();
                return true;
            }
            Err(_) => return false,
        };
        #[cfg(target_os = "linux")]
        if self.saved_password_reveal.is_open() {
            if legacy || !self.ssh_host_modal.open {
                self.saved_password_reveal.close();
            } else {
                self.render_saved_password_reveal(ctx, p);
                return false;
            }
        }

        if let Some((host_id, protocol)) = request {
            if let Some(host) = self.ssh_hosts.iter().find(|host| host.id == host_id) {
                self.ssh_host_modal.open_desktop(host, protocol);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        let ssh_modal_action = render_ssh_host_modal(
            ctx,
            &mut self.ssh_host_modal,
            p,
            self.ssh_probe_timeouts.connection_test_seconds,
            &self.remote_desktop_settings,
            &self.config_path,
            legacy,
        );
        match ssh_modal_action {
            #[cfg(target_os = "linux")]
            ModalAction::RevealSavedPassword(id, protocol) => {
                if let AppSettingsStorage::Protected(owner) = &self.settings_storage {
                    self.saved_password_reveal.open(id, protocol, owner.has_pin());
                    ctx.request_repaint();
                }
            }
            #[cfg(target_os = "linux")]
            ModalAction::SaveProtectedSshHost(mut host, old_id, edits) => {
                use zeroize::Zeroize;
                host.password.zeroize();
                host.password.clear();
                let id = host.id.clone();
                let mut hosts = self.ssh_hosts.clone();
                if let Some(old) = &old_id {
                    let Some(existing) = hosts.iter_mut().find(|h| h.id == *old) else { return true; };
                    *existing = host;
                } else { hosts.push(host); }
                let candidate = self.build_config_snapshot(hosts);
                if let AppSettingsStorage::Protected(owner) = &mut self.settings_storage {
                    match owner.save_host_credentials(candidate, &id, edits) {
                        Ok(config) => {
                            self.ssh_hosts = config.ssh_hosts;
                            self.ssh_host_modal.password.zeroize();
                            self.ssh_host_modal.password.clear();
                            self.ssh_host_modal.clear_desktop_passwords();
                            if let Some(saved) = self.ssh_hosts.iter().find(|h| h.id == id) {
                                self.ssh_host_modal.refresh_saved_profiles(saved);
                            }
                            self.cancel_remote_commands(&id);
                            self.invalidate_remote_host(&id);
                            if let Some(host) = self.ssh_hosts.iter().find(|host| host.id == id) {
                                self.remote_host_lifetime(host);
                            }
                            self.selected_machine = id;
                        }
                        Err(error) => {
                            self.import_status_msg = Some((error, true, Instant::now()));
                            self.ssh_host_modal.open = true;
                        }
                    }
                }
            }
            ModalAction::SaveSshHost(mut new_host, old_id, mut staged) => {
                let previous_hosts = self.ssh_hosts.clone();
                let mut changed = false;
                let host_id = new_host.id.clone();
                if let Some(old) = &old_id {
                    if let Some(pos) = self.ssh_hosts.iter().position(|host| host.id == *old) {
                        let previous = &self.ssh_hosts[pos];
                        crate::remote_desktop::credentials::retain_matching(previous, &mut new_host);
                        if new_host.password == previous.password
                            && crate::ssh_credentials::binding(&new_host) == crate::ssh_credentials::binding(previous)
                        {
                            new_host.credential_ref.clone_from(&previous.credential_ref);
                        }
                        changed = new_host != *previous;
                        self.ssh_hosts[pos] = new_host;
                    } else {
                        self.import_status_msg = Some(("The host was removed before its settings could be saved.".into(), true, Instant::now()));
                        ctx.request_repaint();
                        return true;
                    }
                } else {
                    self.ssh_hosts.push(new_host);
                }
                if self.try_persist_config() {
                    staged.keep();
                    if let Some(saved) = self.ssh_hosts.iter().find(|host| host.id == host_id) {
                        self.ssh_host_modal.refresh_saved_profiles(saved);
                    }
                    self.ssh_host_modal.clear_desktop_passwords();
                    if let Some(old) = &old_id {
                        if changed {
                            self.cancel_remote_commands(old);
                            self.invalidate_remote_host(old);
                            if let Some(host) = self.ssh_hosts.iter().find(|host| host.id == host_id) {
                                self.remote_host_lifetime(host);
                            }
                        }
                    }
                    if old_id.as_ref().is_none_or(|old| self.selected_machine == *old) {
                        self.selected_machine = host_id;
                    }
                } else {
                    self.ssh_hosts = previous_hosts;
                    self.ssh_host_modal.open = true;
                }
            }
            ModalAction::OpenSavedDesktop { target, protocol, verified_listener } => {
                #[cfg(target_os = "linux")]
                if !legacy {
                    if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == target.id && h.host == target.host && h.port == target.port && h.user == target.user).cloned() {
                        let result = self.open_protected_desktop(ctx, &host, protocol).err().map(|e| e.to_string());
                        self.ssh_host_modal.report_desktop_sign_in_error(result);
                    }
                    return false;
                }
                if !self.legacy_settings_action_allowed() {
                    return true;
                }
                use crate::remote_desktop::credentials::DesktopProtocol;
                let saved_host = self.ssh_hosts.iter().find(|host| {
                    host.id == target.id
                        && host.host.trim() == target.host.trim()
                        && host.port == target.port
                        && host.user.trim() == target.user.trim()
                });
                let result = match saved_host {
                    Some(host) if match protocol {
                        DesktopProtocol::Rdp => host.rdp.as_ref().is_some_and(|profile| {
                            profile.enabled && verified_listener.is_none_or(|(port, loopback)| {
                                profile.port == port && profile.gateway.trim().is_empty()
                                    && (!loopback || profile.tunnel_via_ssh)
                            })
                        }),
                        DesktopProtocol::Vnc => host.vnc.as_ref().is_some_and(|profile| profile.enabled),
                    } => {
                        self.desktop_sessions.open(host, &self.remote_desktop_settings, protocol, &self.config_path, self.theme.id_str(), ctx)
                            .map_err(|error| format!("Could not open the {} viewer: {error}", protocol.label()))
                    }
                    _ => Err(if let Some((port, loopback)) = verified_listener {
                        format!("Save an enabled RDP profile with port {port}{}, then open RDP.",
                            if loopback { " and Tunnel via SSH enabled" } else { "" })
                    } else {
                        format!("Save this host with an enabled {} profile before opening the viewer.", protocol.label())
                    }),
                };
                self.ssh_host_modal.report_desktop_sign_in_error(result.err());
                ctx.request_repaint();
            }
            ModalAction::DeleteSshHost(id) => {
                self.ssh_host_modal.open = false;
                self.delete_ssh_host(&id);
            }
            ModalAction::NotifyError(error) => {
                self.import_status_msg = Some((error, true, Instant::now()));
                ctx.request_repaint();
            }
            _ => {}
        }
        false
    }
}
