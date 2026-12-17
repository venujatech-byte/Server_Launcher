impl LauncherApp {
    fn open_remote_desktop(
        &mut self,
        ctx: &Context,
        host: &SshRemoteHost,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
    ) {
        if !self.legacy_settings_action_allowed() {
            return;
        }
        use crate::remote_desktop::credentials::DesktopProtocol;
        let configured = match protocol {
            DesktopProtocol::Rdp => host.rdp.as_ref().is_some_and(|profile| profile.enabled),
            DesktopProtocol::Vnc => host.vnc.as_ref().is_some_and(|profile| profile.enabled),
        };
        let has_password = crate::remote_desktop::credentials::load(host, protocol)
            .ok()
            .flatten()
            .is_some();
        if !configured || !has_password {
            self.ssh_host_modal.open_desktop(host, protocol);
        } else if let Err(error) = self.desktop_sessions.open(
            host,
            &self.remote_desktop_settings,
            protocol,
            &self.config_path,
            self.theme.id_str(),
            ctx,
        ) {
            self.import_status_msg = Some((
                format!("Could not open {} viewer: {error}", protocol.label()),
                true,
                Instant::now(),
            ));
        }
    }
}
