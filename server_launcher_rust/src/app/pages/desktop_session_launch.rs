impl LauncherApp {
    #[cfg(target_os = "linux")]
    fn open_protected_desktop(
        &mut self,
        ctx: &Context,
        host: &SshRemoteHost,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
    ) -> std::io::Result<()> {
        use crate::remote_desktop::credentials::DesktopProtocol;
        let AppSettingsStorage::Protected(owner) = &self.settings_storage else {
            return Err(std::io::Error::other("Protected settings are not unlocked."));
        };
        if !owner.config().is_some_and(|config| config.ssh_hosts.iter().any(|saved| saved == host)) {
            return Err(std::io::Error::other("Open the exact saved, unlocked desktop profile."));
        }
        let port = match protocol {
            DesktopProtocol::Rdp => host.rdp.as_ref().filter(|p| p.enabled && p.tunnel_via_ssh).map(|p| p.port),
            DesktopProtocol::Vnc => host.vnc.as_ref().filter(|p| p.enabled && p.tunnel_via_ssh).map(|p| p.port),
        };
        let target = port.map(|port| crate::remote_desktop::probe::tunnel_target_for_session(host, protocol, port));
        let home = self.config_path.parent().and_then(std::path::Path::parent)
            .ok_or_else(|| std::io::Error::other("Protected settings are unavailable."))?;
        let launch = owner.desktop_launch(home, host, &self.remote_desktop_settings, protocol, target)?;
        self.desktop_sessions.open_protected_direct(launch, self.theme.id_str(), ctx)
    }

    fn open_remote_desktop(
        &mut self,
        ctx: &Context,
        host: &SshRemoteHost,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
    ) {
        #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
        if let AppSettingsStorage::Protected(owner) = &self.settings_storage {
            if !crate::remote_desktop::rdp::launch_fixture::active() {
            use crate::remote_desktop::credentials::DesktopProtocol;
            let result = (|| {
                if protocol != DesktopProtocol::Rdp {
                    return Err(std::io::Error::other("Only the direct RDP fixture is available in the protected viewer lab."));
                }
                let home = self.config_path.parent().and_then(std::path::Path::parent)
                    .ok_or_else(|| std::io::Error::other("Missing protected lab configuration root."))?;
                let grant = owner.lab_rdp_grant(home, host, &self.remote_desktop_settings)?;
                let (started, trust) = grant.handoff(|frame| self.desktop_sessions.open_owned_rdp_lab(frame, ctx))?;
                if started {
                    self.lab_rdp_trust = Some(trust);
                }
                Ok(())
            })();
            if let Err(error) = result {
                self.import_status_msg = Some((error.to_string(), true, Instant::now()));
            }
            return;
            }
        }
        #[cfg(target_os = "linux")]
        if matches!(self.settings_storage, AppSettingsStorage::Protected(_)) {
            if let Err(error) = self.open_protected_desktop(ctx, host, protocol) {
                self.import_status_msg = Some((error.to_string(), true, Instant::now()));
            }
            return;
        }
        if !self.legacy_settings_action_allowed() {
            return;
        }
        use crate::remote_desktop::credentials::DesktopProtocol;
        let configured = match protocol {
            DesktopProtocol::Rdp => host.rdp.as_ref().is_some_and(|profile| profile.enabled),
            DesktopProtocol::Vnc => host.vnc.as_ref().is_some_and(|profile| profile.enabled),
        };
        if !configured {
            self.ssh_host_modal.open_desktop(host, protocol);
        } else if let Err(error) = self.desktop_sessions.open(host, &self.remote_desktop_settings, protocol, &self.config_path, self.theme.id_str(), ctx) {
            self.import_status_msg = Some((format!("Could not open {} viewer: {error}", protocol.label()), true, Instant::now()));
        }
    }
}
