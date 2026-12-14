// Metapackages first, so the APK transaction preview can identify its root target.
pub(crate) const XFCE_REMOVAL_PACKAGES: &[&str] = &[
    "xfce4", "kali-desktop-xfce", "xfce4-meta", "xfce4-session", "xfce4-panel",
    "xfce4-settings", "xfdesktop4", "xfdesktop", "xfwm4", "xfce4-appfinder",
];

use super::super::credentials::DesktopProtocol;
use std::net::IpAddr;

const MAX_REPORT_BYTES: usize = 1024 * 1024;
const MAX_FIELD_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InitSystem {
    Systemd,
    OpenRc,
    Other,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceState {
    NotInstalled,
    InstalledStopped,
    RunningSystemd,
    RunningManual,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Readiness {
    NotInstalled,
    InstalledStopped,
    Failed,
    RunningSystemd,
    RunningManual,
    RunningNotReachable,
    NotReachable,
    HandshakeSucceededUnconfirmed,
    Ready,
    LimitedDetection,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Exposure {
    LocalhostOnly,
    AllInterfaces,
    SpecificAddress(String),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listener {
    pub address: String,
    pub port: u16,
    pub process: Option<String>,
    pub pid: Option<u32>,
    pub owner: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VncDisplay {
    pub display: String,
    pub port: u16,
    pub user: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ServiceInventory {
    pub installed: Option<bool>,
    pub version: Option<String>,
    pub unit_present: Option<bool>,
    pub unit_active: Option<bool>,
    pub connection_enabled: Option<bool>,
    pub windows_service: Option<String>,
    pub unit_enabled: Option<bool>,
    pub unit_failed: Option<bool>,
    pub configured_port: Option<u16>,
    pub configured_loopback: Option<bool>,
    pub manual_process: Option<bool>,
    pub listener_scan_complete: bool,
    pub listeners: Vec<Listener>,
    pub displays: Vec<VncDisplay>,
}

impl ServiceInventory {
    pub(crate) fn has_configured_loopback_listener(&self) -> bool {
        self.listener_scan_complete
            && self.configured_loopback == Some(true)
            && self.unit_active == Some(true)
            && self.exposure() == Exposure::LocalhostOnly
            && self.configured_port.is_some_and(|port| {
                self.listeners.iter().any(|listener| {
                    listener.port == port && listener.address == "127.0.0.1"
                })
            })
    }

    pub(crate) fn state(&self) -> ServiceState {
        if self.unit_failed == Some(true) {
            ServiceState::Failed
        } else if self.unit_active == Some(true) {
            ServiceState::RunningSystemd
        } else if self.manual_process == Some(true) {
            ServiceState::RunningManual
        } else if !self.listeners.is_empty() {
            ServiceState::Unknown
        } else {
            match self.installed {
                Some(false) => ServiceState::NotInstalled,
                Some(true) => ServiceState::InstalledStopped,
                None => ServiceState::Unknown,
            }
        }
    }

    pub(crate) fn exposure(&self) -> Exposure {
        let mut specific = None;
        let mut unknown = false;
        for listener in &self.listeners {
            let address = listener.address.trim_matches(['[', ']']);
            if address == "unknown" {
                unknown = true;
                continue;
            }
            if address == "*"
                || address
                    .parse::<IpAddr>()
                    .is_ok_and(|address| address.is_unspecified())
            {
                return Exposure::AllInterfaces;
            }
            if address == "localhost"
                || address
                    .parse::<IpAddr>()
                    .is_ok_and(|address| address.is_loopback())
            {
                continue;
            }
            specific = Some(listener.address.clone());
        }
        if let Some(address) = specific {
            if unknown {
                Exposure::Unknown
            } else {
                Exposure::SpecificAddress(address)
            }
        } else if unknown {
            Exposure::Unknown
        } else if !self.listeners.is_empty() {
            Exposure::LocalhostOnly
        } else {
            Exposure::Unknown
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VncDisplayMapping {
    Missing,
    Unassigned,
    SshUser,
    OtherUser,
    Ambiguous,
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VncPasswordFileStatus {
    Missing,
    Ready,
    Unsafe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VncLocalhostConfig {
    Confirmed,
    NotConfirmed,
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ServiceInventoryReport {
    pub scan_issue: Option<String>,
    pub os_id: Option<String>,
    pub os_like: Option<String>,
    pub os_version: Option<String>,
    pub windows_admin: Option<bool>,
    pub windows_home_edition: Option<bool>,
    pub windows_rdp_nla: Option<bool>,
    pub windows_sshd_state: Option<String>,
    pub os_pretty_name: Option<String>,
    pub init_system: Option<InitSystem>,
    pub user: Option<String>,
    pub uid: Option<u32>,
    pub sudo_available: Option<bool>,
    pub passwordless_sudo: Option<bool>,
    pub package_manager: Option<String>,
    pub package_scan_complete: Option<bool>,
    pub installed_packages: Vec<InstalledPackage>,
    pub enabled_extra_repositories: Option<String>,
    pub disabled_builder_repo: Option<String>,
    pub epel_release_installed: Option<bool>,
    pub epel_next_release_installed: Option<bool>,
    pub xrdp_sesman_unit_present: Option<bool>,
    pub xrdp_sesman_unit_active: Option<bool>,
    pub xrdp_sesman_unit_enabled: Option<bool>,
    pub desktop_sessions: Vec<String>,
    pub xfce_settings_present: Option<bool>,
    pub xfce_core_executables: Option<String>,
    pub dnf_xfce_group: Option<String>,
    pub rpm_rdp_companions: bool,
    pub rpm_rdp_package_query_complete: Option<bool>,
    pub rpm_rdp_available_packages: Vec<String>,
    pub rpm_vnc_package_query_complete: Option<bool>,
    pub rpm_vnc_available_packages: Vec<String>,
    pub rdp_session_file: Option<bool>,
    pub rdp_session_owned: Option<String>,
    pub xrdp_ssl_cert_member: Option<bool>,
    pub vnc_session_file: Option<bool>,
    pub vnc_session_owned: Option<String>,
    pub vnc_display_one_mapping: Option<VncDisplayMapping>,
    pub vnc_display_one_template_available: Option<bool>,
    pub vnc_display_one_unit_present: Option<bool>,
    pub vnc_display_one_unit_active: Option<bool>,
    pub vnc_only_enabled_apt_display_one: bool,
    pub vnc_password_file_status: Option<VncPasswordFileStatus>,
    pub vnc_localhost_config: Option<VncLocalhostConfig>,
    pub vnc_xstartup_xdg: bool,
    pub vnc_xstartup_legacy: bool,
    pub vnc_managed_session_config: bool,
    pub audio_stack: Option<String>,
    pub xrdp_audio_installed: Option<bool>,
    pub xrdp_audio_package: Option<String>,
    pub xrdp_audio_removed: Vec<String>,
    pub xrdp_audio_files_present: Option<bool>,
    pub xrdp_audio_candidate: Option<String>,
    pub firewall_hints: Vec<String>,
    pub available_memory_mb: Option<u64>,
    pub free_disk_mb: Option<u64>,
    pub total_memory_mb: Option<u64>,
    pub total_disk_mb: Option<u64>,
    pub rdp: ServiceInventory,
    pub vnc: ServiceInventory,
    pub rdp_handshake: Option<Result<String, String>>,
    pub vnc_handshake: Option<Result<String, String>>,
    pub raw_output: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct InstalledPackage {
    pub name: String,
    pub version: String,
}

impl ServiceInventoryReport {
    pub(crate) fn xrdp_audio_stack_mismatch(&self) -> bool {
        matches!(
            (self.audio_stack.as_deref(), self.xrdp_audio_package.as_deref()),
            (Some("PulseAudio"), Some("pipewire-module-xrdp"))
                | (Some("PipeWire"), Some("pulseaudio-module-xrdp"))
        )
    }

    pub(crate) fn service(&self, protocol: DesktopProtocol) -> &ServiceInventory {
        match protocol {
            DesktopProtocol::Rdp => &self.rdp,
            DesktopProtocol::Vnc => &self.vnc,
        }
    }

    pub(crate) fn handshake(&self, protocol: DesktopProtocol) -> Option<&Result<String, String>> {
        match protocol {
            DesktopProtocol::Rdp => self.rdp_handshake.as_ref(),
            DesktopProtocol::Vnc => self.vnc_handshake.as_ref(),
        }
    }

    pub(crate) fn readiness(&self, protocol: DesktopProtocol) -> Readiness {
        let service = self.service(protocol);
        let state = service.state();
        let running = matches!(state, ServiceState::RunningSystemd | ServiceState::RunningManual);
        match self.handshake(protocol) {
            Some(Ok(_)) if running => Readiness::Ready,
            Some(Ok(_)) => Readiness::HandshakeSucceededUnconfirmed,
            Some(Err(_)) if running => Readiness::RunningNotReachable,
            Some(Err(_)) => Readiness::NotReachable,
            None => match state {
                ServiceState::NotInstalled => Readiness::NotInstalled,
                ServiceState::InstalledStopped => Readiness::InstalledStopped,
                ServiceState::Failed => Readiness::Failed,
                ServiceState::RunningSystemd => Readiness::RunningSystemd,
                ServiceState::RunningManual => Readiness::RunningManual,
                ServiceState::Unknown
                    if self.os_id.is_none()
                        || !matches!(self.init_system, Some(InitSystem::Systemd)) =>
                {
                    Readiness::LimitedDetection
                }
                ServiceState::Unknown => Readiness::Unknown,
            },
        }
    }
}

impl ServiceInventoryReport {
    pub(crate) fn has_xfce_session(&self) -> bool {
        self.desktop_sessions.iter().any(|name| name.eq_ignore_ascii_case("xfce"))
    }

    pub(crate) fn xfce_removal_verified(&self) -> bool {
        self.package_scan_complete == Some(true)
            && !self.has_xfce_session()
            && self.xfce_core_executables.as_deref() == Some("")
            && !self.installed_packages.iter().any(|package| {
                XFCE_REMOVAL_PACKAGES.contains(&package.name.as_str())
            })
    }
}

include!("model/parse.rs");
include!("model/tests.rs");
