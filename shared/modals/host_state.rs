#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RemotePcTab {
    #[default]
    General,
    Ssh,
    Rdp,
    Vnc,
}

#[derive(Default)]
pub struct SshHostModalState {
    tab: RemotePcTab,
    scroll_to_top: bool,
    vnc_advanced_open: bool,
    vnc_notes_open: bool,
    vnc_port_text: String,
    rdp_probe: crate::remote_desktop::probe::ProbeControl,
    vnc_probe: crate::remote_desktop::probe::ProbeControl,
    server_detection: crate::remote_desktop::probe::ServerDetection,
    rdp_password: crate::remote_desktop::editor::PasswordDraft,
    vnc_password: crate::remote_desktop::editor::PasswordDraft,
    pending_save: Option<std::sync::mpsc::Receiver<RemotePcSaveResult>>,
    saved_host: Option<crate::config::SshRemoteHost>,
    pub open: bool,
    pub is_edit: bool,
    pub editing_id: Option<String>,
    pub name: String,
    pub host: String,
    pub port_str: String,
    pub user: String,
    pub key_path: String,
    pub password: String,
    pub show_password: bool,
    pub remote_cwd: String,
    pub test_result: Option<Result<String, String>>,
    pending_test: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    pub use_agent: bool,
    pub strict_host_key: bool,
    ssh_credential_ref: Option<String>,
    rdp: Option<crate::remote_desktop::profile::RdpProfile>,
    vnc: Option<crate::remote_desktop::profile::VncProfile>,
}

type RemotePcSaveResult = Result<
    (
        crate::config::SshRemoteHost,
        crate::remote_desktop::credentials::StagedCredentials,
    ),
    String,
>;

impl SshHostModalState {
    fn remote_detection_host(&self) -> crate::config::SshRemoteHost {
        let mut vnc = self.vnc.clone();
        if let (Some(profile), Some(port)) = (
            vnc.as_mut(),
            crate::remote_desktop::editor::vnc_port(&self.vnc_port_text, &self.host),
        ) {
            profile.port = port;
        }
        crate::config::SshRemoteHost {
            id: self
                .editing_id
                .clone()
                .unwrap_or_else(|| "remote-probe".into()),
            name: self.name.clone(),
            host: self.host.clone(),
            port: self.port_str.parse().unwrap_or(22),
            user: self.user.clone(),
            key_path: self.key_path.clone(),
            password: self.password.clone(),
            credential_ref: self.ssh_credential_ref.clone(),
            remote_cwd: self.remote_cwd.clone(),
            use_agent: self.use_agent,
            strict_host_key: self.strict_host_key,
            rdp: self.rdp.clone(),
            vnc,
        }
    }

    fn host_for_save(&self) -> crate::config::SshRemoteHost {
        let mut host = self.remote_detection_host();
        host.host = self.host.trim().to_owned();
        host.name = if self.name.trim().is_empty() {
            host.host.clone()
        } else {
            self.name.trim().to_owned()
        };
        host.port = self.port_str.trim().parse().unwrap_or(22);
        host.user = if self.user.trim().is_empty() {
            "ubuntu".to_owned()
        } else {
            self.user.trim().to_owned()
        };
        host.key_path = self.key_path.trim().to_owned();
        host.password = self.password.trim().to_owned();
        host.remote_cwd = self.remote_cwd.trim().to_owned();
        host
    }

    fn has_changes(&self, draft: &crate::config::SshRemoteHost) -> bool {
        self.saved_host.as_ref() != Some(draft)
            || !self.rdp_password.value.is_empty()
            || !self.vnc_password.value.is_empty()
    }

    fn open_saved_desktop(
        &self,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
        verified_listener: Option<(u16, bool)>,
    ) -> ModalAction {
        let mut target = self.remote_detection_host();
        target.password.clear();
        ModalAction::OpenSavedDesktop { target, protocol, verified_listener }
    }

    pub(crate) fn report_desktop_sign_in_error(&mut self, message: Option<String>) {
        self.server_detection.report_desktop_sign_in_error(message);
    }

    pub(crate) fn refresh_saved_profiles(&mut self, host: &crate::config::SshRemoteHost) {
        self.rdp.clone_from(&host.rdp);
        self.vnc.clone_from(&host.vnc);
        self.ssh_credential_ref.clone_from(&host.credential_ref);
        if self.is_edit && self.editing_id.as_deref() == Some(host.id.as_str()) {
            self.saved_host = Some(host.clone());
        }
    }

    pub(crate) fn clear_desktop_passwords(&mut self) {
        self.pending_save = None;
        self.rdp_password = Default::default();
        self.vnc_password = Default::default();
    }

    fn save_desktop_passwords(&mut self, mut host: crate::config::SshRemoteHost, ctx: &Context) {
        use crate::remote_desktop::credentials::{DesktopProtocol, StagedCredentials};
        let rdp = self.rdp_password.value.clone();
        let vnc = self.vnc_password.value.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        self.pending_save = Some(receiver);
        let ctx = ctx.clone();
        launcher_core::runtime_work::spawn(move || {
            let mut staged = StagedCredentials::default();
            let result = (|| {
                staged
                    .stage(&mut host, DesktopProtocol::Rdp, rdp)
                    .map_err(|error| format!("RDP password: {error}"))?;
                staged
                    .stage(&mut host, DesktopProtocol::Vnc, vnc)
                    .map_err(|error| format!("VNC password: {error}"))?;
                Ok((host, staged))
            })();
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }

    pub fn open_add(&mut self) {
        self.tab = RemotePcTab::General;
        self.rdp_probe = Default::default();
        self.scroll_to_top = true;
        self.vnc_advanced_open = true;
        self.vnc_notes_open = true;
        self.vnc_probe = Default::default();
        self.server_detection = Default::default();
        self.clear_desktop_passwords();
        self.open = true;
        self.is_edit = false;
        self.saved_host = None;
        self.editing_id = None;
        self.name = String::new();
        self.host = String::new();
        self.port_str = "22".to_string();
        self.user = "ubuntu".to_string();
        self.key_path = String::new();
        self.password = String::new();
        self.show_password = false;
        self.remote_cwd = String::new();
        self.test_result = None;
        self.pending_test = None;
        self.use_agent = true;
        self.strict_host_key = false;
        self.ssh_credential_ref = None;
        self.rdp = None;
        self.vnc = None;
        self.vnc_port_text = DEFAULT_VNC_PORT.to_string();
    }

    pub(crate) fn open_desktop(
        &mut self,
        host: &crate::config::SshRemoteHost,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
    ) {
        use crate::remote_desktop::credentials::DesktopProtocol;
        self.open_edit(host);
        self.tab = match protocol {
            DesktopProtocol::Rdp => RemotePcTab::Rdp,
            DesktopProtocol::Vnc => RemotePcTab::Vnc,
        };
        self.scroll_to_top = true;
    }

    pub fn open_edit(&mut self, h: &crate::config::SshRemoteHost) {
        self.tab = RemotePcTab::General;
        self.rdp_probe = Default::default();
        self.scroll_to_top = true;
        self.vnc_advanced_open = true;
        self.vnc_notes_open = true;
        self.vnc_probe = Default::default();
        self.server_detection = Default::default();
        self.clear_desktop_passwords();
        self.open = true;
        self.is_edit = true;
        self.editing_id = Some(h.id.clone());
        self.name = h.name.clone();
        self.host = h.host.clone();
        self.port_str = h.port.to_string();
        self.user = h.user.clone();
        self.key_path = h.key_path.clone();
        self.password = h.password.clone();
        self.show_password = false;
        self.remote_cwd = h.remote_cwd.clone();
        self.test_result = None;
        self.pending_test = None;
        self.use_agent = h.use_agent;
        self.strict_host_key = h.strict_host_key;
        self.ssh_credential_ref = h.credential_ref.clone();
        self.rdp = h.rdp.clone();
        self.vnc = h.vnc.clone();
        self.vnc_port_text = h
            .vnc
            .as_ref()
            .map_or(DEFAULT_VNC_PORT, |profile| profile.port)
            .to_string();
        self.saved_host = Some(self.host_for_save());
    }
}
