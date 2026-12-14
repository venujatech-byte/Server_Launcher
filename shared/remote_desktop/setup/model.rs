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

/// Parse the bounded SLD/1 TSV protocol emitted by the read-only SSH inventory script.
/// Records are `SLD/1<TAB>field<TAB>scope<TAB>key<TAB>percent-encoded-value`; listener
/// records are `SLD/1<TAB>listener<TAB>scope<TAB>address<TAB>port<TAB>process<TAB>pid<TAB>owner`.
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

pub(crate) fn parse_inventory(input: &str) -> Result<ServiceInventoryReport, String> {
    parse_inventory_records(input, false)
}

pub(super) fn parse_inventory_for_display(input: &str) -> Result<ServiceInventoryReport, String> {
    parse_inventory_records(input, true)
}

fn parse_inventory_records(input: &str, allow_partial: bool) -> Result<ServiceInventoryReport, String> {
    if input.len() > MAX_REPORT_BYTES {
        return Err("The remote service inventory exceeded the 1 MiB limit.".into());
    }

    let mut report = ServiceInventoryReport {
        raw_output: input.to_owned(),
        ..Default::default()
    };
    let mut seen = std::collections::HashSet::new();
    let mut in_records = false;
    let mut ended = false;

    for line in input.lines() {
        if line.len() > MAX_FIELD_BYTES * 2 {
            let error = "The remote service inventory contains an oversized record.";
            if !allow_partial {
                return Err(error.into());
            }
            report.scan_issue.get_or_insert_with(|| error.into());
            continue;
        }
        let fields = line.split('\t').collect::<Vec<_>>();
        if fields.len() == 2 && fields[0] == "SLD/1" && fields[1] == "begin" {
            if in_records || ended {
                let error = "The remote service inventory has invalid record boundaries.";
                if !allow_partial {
                    return Err(error.into());
                }
                report.scan_issue.get_or_insert_with(|| error.into());
                break;
            }
            in_records = true;
            continue;
        }
        if fields.len() == 2 && fields[0] == "SLD/1" && fields[1] == "end" {
            if !in_records || ended {
                let error = "The remote service inventory has invalid record boundaries.";
                if !allow_partial {
                    return Err(error.into());
                }
                report.scan_issue.get_or_insert_with(|| error.into());
                break;
            }
            in_records = false;
            ended = true;
            continue;
        }
        if !in_records {
            continue;
        }
        if fields.first() != Some(&"SLD/1") {
            if fields.first().is_some_and(|field| field.starts_with("SLD/")) {
                let error = "The remote service inventory uses an unsupported format version.";
                if !allow_partial {
                    return Err(error.into());
                }
                report.scan_issue.get_or_insert_with(|| error.into());
                continue;
            }
            continue;
        }
        let record = (|| -> Result<(), String> {
            match fields.get(1).copied() {
                Some("field") if fields.len() == 5 => {
                    let scope = fields[2];
                    let key = fields[3];
                    let value = decode_field(fields[4])?;
                    if value.len() > MAX_FIELD_BYTES {
                        return Err("The remote service inventory contains an oversized value.".into());
                    }
                    let repeated = (scope == "host"
                        && matches!(key, "desktop_session" | "firewall_hint" | "xrdp_audio_removed" | "installed_package" | "rpm_rdp_available_package" | "rpm_vnc_available_package"))
                        || (scope == "vnc" && key == "display");
                    let unique_key = format!("{scope}.{key}");
                    if !repeated && !seen.insert(unique_key.clone()) {
                        return Err(format!("The remote service inventory repeats {scope}.{key}."));
                    }
                    set_field(&mut report, scope, key, &value)?;
                }
                Some("listener") if fields.len() == 8 => {
                    let listener = Listener {
                        address: decode_field(fields[3])?,
                        port: parse_number(fields[4], "listener port")?,
                        process: optional_field(fields[5])?,
                        pid: optional_number(fields[6], "listener PID")?,
                        owner: optional_field(fields[7])?,
                    };
                    if listener.port == 0 || listener.address.is_empty() {
                        return Err("The remote service inventory contains an invalid listener.".into());
                    }
                    service_mut(&mut report, fields[2])?
                        .listeners
                        .push(listener);
                }
                Some("display") if fields.len() == 6 && fields[2] == "vnc" => {
                    let display = decode_field(fields[3])?;
                    if !display
                        .strip_prefix(':')
                        .is_some_and(|number| number.parse::<u16>().is_ok())
                    {
                        return Err("The remote service inventory contains an invalid VNC display.".into());
                    }
                    let port = parse_number(fields[4], "VNC display port")?;
                    if port == 0 {
                        return Err("The remote service inventory contains an invalid VNC display port.".into());
                    }
                    report.vnc.displays.push(VncDisplay {
                        display,
                        port,
                        user: optional_field(fields[5])?,
                    });
                }
                Some("field") | Some("listener") | Some("display") => {
                    return Err("The remote service inventory contains a malformed SLD/1 record.".into())
                }
                _ => {}
            }
            Ok(())
        })();
        if let Err(error) = record {
            if !allow_partial {
                return Err(error);
            }
            report.scan_issue.get_or_insert(error);
        }
    }

    if !ended || in_records {
        let error = "The remote service inventory is incomplete.";
        if !allow_partial {
            return Err(error.into());
        }
        report.scan_issue.get_or_insert_with(|| error.into());
    }
    if report.scan_issue.is_some() {
        if report.os_id.is_none() && report.user.is_none() && report.os_pretty_name.is_none()
            && report.rdp.installed.is_none() && report.vnc.installed.is_none()
            && report.rdp.listeners.is_empty() && report.vnc.listeners.is_empty()
        {
            return Err(report.scan_issue.unwrap_or_default());
        }
        report.package_scan_complete = None;
        report.rdp.listener_scan_complete = false;
        report.vnc.listener_scan_complete = false;
    }

    Ok(report)
}

fn set_field(
    report: &mut ServiceInventoryReport,
    scope: &str,
    key: &str,
    value: &str,
) -> Result<(), String> {
    if scope == "host" {
        match key {
            "os_id" => report.os_id = nonempty(value),
            "os_like" => report.os_like = nonempty(value),
            "os_version" => report.os_version = nonempty(value),
            "windows_home_edition" => report.windows_home_edition = Some(parse_bool(value)?),
            "windows_rdp_nla" => report.windows_rdp_nla = Some(parse_bool(value)?),
            "windows_admin" => report.windows_admin = Some(parse_bool(value)?),
            "windows_sshd_state" => report.windows_sshd_state = nonempty(value),
            "os_pretty_name" => report.os_pretty_name = nonempty(value),
            "init" => {
                report.init_system = Some(match value {
                    "systemd" => InitSystem::Systemd,
                    "openrc" => InitSystem::OpenRc,
                    "other" => InitSystem::Other,
                    "unknown" => InitSystem::Unknown,
                    _ => return Err("The remote service inventory has an invalid init value.".into()),
                })
            }
            "user" => report.user = nonempty(value),
            "uid" => report.uid = Some(parse_number(value, "uid")?),
            "sudo_available" => report.sudo_available = Some(parse_bool(value)?),
            "passwordless_sudo" => report.passwordless_sudo = Some(parse_bool(value)?),
            "package_manager" => report.package_manager = nonempty(value),
            "package_scan_complete" => report.package_scan_complete = Some(parse_bool(value)?),
            "installed_package" => {
                let (name, version) = value
                    .split_once('@')
                    .ok_or("The inventory contains an invalid installed package record.")?;
                let known_server_package = matches!(
                    name,
                    "xrdp"
                        | "xrdp-openrc"
                        | "xorgxrdp"
                        | "xrdp-selinux"
                        | "pipewire-module-xrdp"
                        | "pulseaudio-module-xrdp"
                        | "tigervnc"
                        | "tigervnc-standalone-server"
                        | "tigervnc-tools"
                        | "tigervnc-server"
                        | "tigervnc-server-minimal"
                        | "tigervnc-x11-server"
                        | "tigervnc-openrc"
                        | "xorg-x11-Xvnc"
                        | "dbus-x11"
                        | "xclip"
                );
                if version.is_empty() || (!known_server_package && !XFCE_REMOVAL_PACKAGES.contains(&name)) {
                    return Err("The inventory contains an unsupported installed package record.".into());
                }
                report.installed_packages.push(InstalledPackage {
                    name: name.to_owned(),
                    version: version.to_owned(),
                });
            }
            "enabled_extra_repositories" => report.enabled_extra_repositories = Some(value.to_owned()),
            "disabled_builder_repo" => report.disabled_builder_repo = nonempty(value),
            "epel_release_installed" => report.epel_release_installed = Some(parse_bool(value)?),
            "epel_next_release_installed" => report.epel_next_release_installed = Some(parse_bool(value)?),
            "xrdp_sesman_unit_present" => report.xrdp_sesman_unit_present = Some(parse_bool(value)?),
            "xrdp_sesman_unit_active" => report.xrdp_sesman_unit_active = Some(parse_bool(value)?),
            "xrdp_sesman_unit_enabled" => report.xrdp_sesman_unit_enabled = Some(parse_bool(value)?),
            "xfce_core_executables" => report.xfce_core_executables = Some(value.to_owned()),
            "xfce_settings_present" => report.xfce_settings_present = Some(parse_bool(value)?),
            "rdp_session_file" => report.rdp_session_file = Some(parse_bool(value)?),
            "rdp_session_owned" => {
                if matches!(value, "debian" | "el" | "suse" | "alpine-xsession" | "alpine-xinitrc") {
                    report.rdp_session_owned = Some(value.to_owned());
                } else {
                    return Err("The inventory contains an unsupported RDP session ownership marker.".into());
                }
            }
            "xrdp_ssl_cert_member" => report.xrdp_ssl_cert_member = Some(parse_bool(value)?),
            "vnc_xstartup_xdg" => report.vnc_xstartup_xdg = parse_bool(value)?,
            "vnc_xstartup_legacy" => report.vnc_xstartup_legacy = parse_bool(value)?,
            "vnc_managed_session_config" => report.vnc_managed_session_config = parse_bool(value)?,
            "vnc_display_one_mapping" => {
                report.vnc_display_one_mapping = Some(match value {
                    "missing" => VncDisplayMapping::Missing,
                    "unassigned" => VncDisplayMapping::Unassigned,
                    "ssh-user" => VncDisplayMapping::SshUser,
                    "other-user" => VncDisplayMapping::OtherUser,
                    "ambiguous" => VncDisplayMapping::Ambiguous,
                    "invalid" => VncDisplayMapping::Invalid,
                    _ => {
                        return Err("The inventory has an invalid VNC display mapping state.".into())
                    }
                });
            }
            "vnc_display_one_template_available" => {
                report.vnc_display_one_template_available = Some(parse_bool(value)?);
            }
            "vnc_display_one_unit_present" => {
                report.vnc_display_one_unit_present = Some(parse_bool(value)?);
            }
            "vnc_only_enabled_apt_display_one" => report.vnc_only_enabled_apt_display_one = parse_bool(value)?,
            "vnc_display_one_unit_active" => {
                report.vnc_display_one_unit_active = Some(parse_bool(value)?);
            }
            "vnc_password_file_status" => {
                report.vnc_password_file_status = Some(match value {
                    "missing" => VncPasswordFileStatus::Missing,
                    "ready" => VncPasswordFileStatus::Ready,
                    "unsafe" => VncPasswordFileStatus::Unsafe,
                    _ => {
                        return Err("The inventory has an invalid VNC password-file state.".into())
                    }
                });
            }
            "vnc_localhost_config" => {
                report.vnc_localhost_config = Some(match value {
                    "confirmed" => VncLocalhostConfig::Confirmed,
                    "not-confirmed" => VncLocalhostConfig::NotConfirmed,
                    "unknown" => VncLocalhostConfig::Unknown,
                    _ => return Err("The inventory has an invalid VNC localhost configuration state.".into()),
                });
            }
            "vnc_session_file" => report.vnc_session_file = Some(parse_bool(value)?),
            "vnc_session_owned" => {
                if matches!(value, "legacy" | "xdg" | "fedora" | "rpm-legacy" | "rpm-xdg") {
                    report.vnc_session_owned = Some(value.to_owned());
                } else {
                    return Err("The inventory contains an unsupported VNC session ownership marker.".into());
                }
            }
            "audio_stack" => report.audio_stack = nonempty(value),
            "xrdp_audio_removed" => {
                if matches!(value, "pipewire-module-xrdp" | "pulseaudio-module-xrdp") {
                    report.xrdp_audio_removed.push(value.to_owned());
                }
            }
            "xrdp_audio_package" => report.xrdp_audio_package = nonempty(value),
            "xrdp_audio_files_present" => report.xrdp_audio_files_present = Some(parse_bool(value)?),
            "xrdp_audio_installed" => report.xrdp_audio_installed = Some(parse_bool(value)?),
            "xrdp_audio_candidate" => report.xrdp_audio_candidate = nonempty(value),
            "dnf_xfce_group" => report.dnf_xfce_group = nonempty(value),
            "rpm_rdp_companions" => report.rpm_rdp_companions = parse_bool(value)?,
            "rpm_rdp_package_query_complete" => {
                report.rpm_rdp_package_query_complete = Some(parse_bool(value)?)
            }
            "rpm_rdp_available_package" => {
                if matches!(value, "xrdp" | "xorgxrdp" | "xrdp-selinux" | "pipewire-module-xrdp" | "pulseaudio-module-xrdp") {
                    report.rpm_rdp_available_packages.push(value.to_owned());
                }
            }
            "rpm_vnc_package_query_complete" => {
                report.rpm_vnc_package_query_complete = Some(parse_bool(value)?)
            }
            "rpm_vnc_available_package" => {
                if matches!(value, "tigervnc-server" | "tigervnc-x11-server" | "xorg-x11-Xvnc") {
                    report.rpm_vnc_available_packages.push(value.to_owned());
                }
            }
            "desktop_session" => {
                if !value.is_empty() {
                    report.desktop_sessions.push(value.to_owned());
                }
            }
            "firewall_hint" => {
                if !value.is_empty() {
                    report.firewall_hints.push(value.to_owned());
                }
            }
            "available_memory_mb" => {
                report.available_memory_mb = Some(parse_number(value, "available memory")?)
            }
            "free_disk_mb" => report.free_disk_mb = Some(parse_number(value, "free disk")?),
            "total_memory_mb" => report.total_memory_mb = Some(parse_number(value, "total memory")?),
            "total_disk_mb" => report.total_disk_mb = Some(parse_number(value, "total disk")?),
            _ => {}
        }
        return Ok(());
    }

    let service = service_mut(report, scope)?;
    match key {
        "installed" => service.installed = Some(parse_bool(value)?),
        "version" => service.version = nonempty(value),
        "unit_present" => service.unit_present = Some(parse_bool(value)?),
        "unit_active" => service.unit_active = Some(parse_bool(value)?),
        "connection_enabled" => service.connection_enabled = Some(parse_bool(value)?),
        "windows_service" => service.windows_service = nonempty(value),
        "unit_enabled" => service.unit_enabled = Some(parse_bool(value)?),
        "unit_failed" => service.unit_failed = Some(parse_bool(value)?),
        "configured_loopback" => service.configured_loopback = Some(parse_bool(value)?),
        "configured_port" => {
            let port = parse_number(value, "configured port")?;
            if port == 0 {
                return Err("The remote service inventory has an invalid configured port.".into());
            }
            service.configured_port = Some(port);
        }
        "manual_process" => service.manual_process = Some(parse_bool(value)?),
        "listener_scan_complete" => service.listener_scan_complete = parse_bool(value)?,
        _ => {}
    }
    Ok(())
}

fn service_mut<'a>(
    report: &'a mut ServiceInventoryReport,
    scope: &str,
) -> Result<&'a mut ServiceInventory, String> {
    match scope {
        "rdp" => Ok(&mut report.rdp),
        "vnc" => Ok(&mut report.vnc),
        _ => Err("The remote service inventory uses an invalid protocol scope.".into()),
    }
}

fn decode_field(value: &str) -> Result<String, String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let pair = bytes
                .get(index + 1..index + 3)
                .ok_or_else(|| "The remote service inventory has invalid escaping.".to_owned())?;
            let hex = std::str::from_utf8(pair)
                .ok()
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(|| "The remote service inventory has invalid escaping.".to_owned())?;
            decoded.push(hex);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded)
        .map_err(|_| "The remote service inventory contains invalid UTF-8.".into())
}

fn optional_field(value: &str) -> Result<Option<String>, String> {
    let value = decode_field(value)?;
    Ok(nonempty(&value))
}

fn optional_number(value: &str, name: &str) -> Result<Option<u32>, String> {
    if value.is_empty() || value == "-" {
        Ok(None)
    } else {
        parse_number(value, name).map(Some)
    }
}

fn parse_number<T>(value: &str, name: &str) -> Result<T, String>
where
    T: std::str::FromStr,
{
    value
        .parse()
        .map_err(|_| format!("The remote service inventory has an invalid {name}."))
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value {
        "1" => Ok(true),
        "0" => Ok(false),
        _ => Err("The remote service inventory has an invalid boolean value.".into()),
    }
}

fn nonempty(value: &str) -> Option<String> {
    (!value.is_empty() && value != "-").then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "banner from ssh\nSLD/1\tbegin\nSLD/1\tfield\thost\tos_id\tubuntu\nSLD/1\tfield\thost\tinit\tsystemd\nSLD/1\tfield\thost\tuser\troot\nSLD/1\tfield\thost\txrdp_sesman_unit_present\t0\nSLD/1\tfield\thost\txrdp_sesman_unit_active\t0\nSLD/1\tfield\thost\txrdp_sesman_unit_enabled\t0\nSLD/1\tfield\trdp\tinstalled\t1\nSLD/1\tfield\trdp\tunit_active\t1\nSLD/1\tfield\trdp\tunit_enabled\t1\nSLD/1\tlistener\trdp\t0.0.0.0\t3389\t-\t-\t-\nSLD/1\tfield\tvnc\tinstalled\t1\nSLD/1\tfield\tvnc\tmanual_process\t1\nSLD/1\tlistener\tvnc\t0.0.0.0\t5901\tXtigervnc\t26146\tubuntu\nSLD/1\tdisplay\tvnc\t:1\t5901\tubuntu\nSLD/1\tend\n";

    #[test]
    fn parses_resource_capacity_when_reported() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tavailable_memory_mb\t329\n",
            "SLD/1\tfield\thost\ttotal_memory_mb\t2560\n",
            "SLD/1\tfield\thost\tfree_disk_mb\t12280\n",
            "SLD/1\tfield\thost\ttotal_disk_mb\t21924\n",
            "SLD/1\tend\n",
        )).unwrap();
        assert_eq!(report.available_memory_mb, Some(329));
        assert_eq!(report.total_memory_mb, Some(2560));
        assert_eq!(report.free_disk_mb, Some(12280));
        assert_eq!(report.total_disk_mb, Some(21924));
    }

    #[test]
    fn parses_rdp_without_process_and_manual_vnc_on_display_one_port() {
        let report = parse_inventory(SAMPLE).unwrap();
        assert_eq!(report.os_id.as_deref(), Some("ubuntu"));
        assert_eq!(report.init_system, Some(InitSystem::Systemd));
        assert_eq!(report.rdp.listeners[0].port, 3389);
        assert_eq!(report.rdp.unit_enabled, Some(true));
        assert_eq!(report.xrdp_sesman_unit_present, Some(false));
        assert_eq!(report.xrdp_sesman_unit_active, Some(false));
        assert_eq!(report.xrdp_sesman_unit_enabled, Some(false));
        assert_eq!(report.rdp.listeners[0].process, None);
        assert_eq!(report.vnc.listeners[0].port, 5901);
        assert_eq!(report.vnc.listeners[0].process.as_deref(), Some("Xtigervnc"));
        assert_eq!(report.vnc.manual_process, Some(true));
        assert_eq!(report.vnc.displays[0].display, ":1");
        assert_eq!(report.vnc.displays[0].port, 5901);
    }

    #[test]
    fn parses_cache_only_rpm_package_availability_evidence() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trpm_rdp_package_query_complete\t1\n",
            "SLD/1\tfield\thost\trpm_rdp_available_package\txrdp\n",
            "SLD/1\tfield\thost\trpm_rdp_available_package\txorgxrdp\n",
            "SLD/1\tfield\thost\trpm_rdp_available_package\txrdp-selinux\n",
            "SLD/1\tfield\thost\trpm_rdp_available_package\tpulseaudio-module-xrdp\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.rpm_rdp_package_query_complete, Some(true));
        assert_eq!(
            report.rpm_rdp_available_packages,
            ["xrdp", "xorgxrdp", "xrdp-selinux", "pulseaudio-module-xrdp"]
        );
    }

    #[test]
    fn parses_cache_only_rpm_vnc_package_availability_evidence() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trpm_vnc_package_query_complete\t1\n",
            "SLD/1\tfield\thost\trpm_vnc_available_package\ttigervnc-server\n",
            "SLD/1\tfield\thost\trpm_vnc_available_package\ttigervnc-x11-server\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.rpm_vnc_package_query_complete, Some(true));
        assert_eq!(report.rpm_vnc_available_packages, ["tigervnc-server", "tigervnc-x11-server"]);
    }

    #[test]
    fn parses_rpm_audio_module_scan_evidence() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\txrdp_audio_installed\t1\n",
            "SLD/1\tfield\thost\txrdp_audio_package\tpipewire-module-xrdp\n",
            "SLD/1\tfield\thost\txrdp_audio_files_present\t1\n",
            "SLD/1\tfield\thost\txrdp_audio_removed\tpulseaudio-module-xrdp\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.xrdp_audio_installed, Some(true));
        assert_eq!(report.xrdp_audio_package.as_deref(), Some("pipewire-module-xrdp"));
        assert_eq!(report.xrdp_audio_files_present, Some(true));
        assert_eq!(report.xrdp_audio_removed, ["pulseaudio-module-xrdp"]);
    }

    #[test]
    fn accepts_xclip_in_vnc_setup_inventory() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tpackage_scan_complete\t1\n",
            "SLD/1\tfield\thost\tinstalled_package\txclip@0.13-3\n",
            "SLD/1\tfield\tvnc\tlistener_scan_complete\t1\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.package_scan_complete, Some(true));
        assert!(report.vnc.listener_scan_complete);
        assert_eq!(report.installed_packages[0].name, "xclip");
        assert_eq!(report.installed_packages[0].version, "0.13-3");
    }

    #[test]
    fn partial_display_scan_keeps_fields_around_bad_records() {
        let input = concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tos_id\tubuntu\n",
            "SLD/1\tfield\thost\tinstalled_package\tunknown-package@1.0\n",
            "SLD/1\tfield\tvnc\tinstalled\t0\n",
            "SLD/1\tfield\tvnc\tlistener_scan_complete\t1\n",
        );
        assert!(parse_inventory(input).is_err());
        let report = parse_inventory_for_display(input).unwrap();
        assert_eq!(report.os_id.as_deref(), Some("ubuntu"));
        assert_eq!(report.vnc.installed, Some(false));
        assert!(report.scan_issue.is_some());
        assert!(!report.vnc.listener_scan_complete);
    }

    #[test]
    fn accepts_remaining_desktop_packages_and_tigervnc_minimal_inventory() {
        let mut inventory = String::from("SLD/1\tbegin\n");
        for name in XFCE_REMOVAL_PACKAGES.iter().copied().chain(["tigervnc-server-minimal"]) {
            inventory.push_str(&format!("SLD/1\tfield\thost\tinstalled_package\t{name}@1.0\n"));
        }
        inventory.push_str("SLD/1\tfield\trdp\tinstalled\t0\nSLD/1\tfield\tvnc\tinstalled\t0\nSLD/1\tend\n");
        let report = parse_inventory(&inventory).unwrap();
        assert_eq!(report.installed_packages.len(), XFCE_REMOVAL_PACKAGES.len() + 1);
        assert_eq!(report.rdp.installed, Some(false));
        assert_eq!(report.vnc.installed, Some(false));
    }

    #[test]
    fn parses_package_inventory_used_for_ownership_tracking() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tpackage_scan_complete\t1\n",
            "SLD/1\tfield\thost\tinstalled_package\txrdp-openrc@0.10.4-r0\n",
            "SLD/1\tfield\thost\tinstalled_package\txfce4@4.20.0\n",
            "SLD/1\tfield\thost\tinstalled_package\tdbus-x11@1.16.2\n",
            "SLD/1\tfield\thost\tinstalled_package\tpipewire-module-xrdp@0.4.0\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.package_scan_complete, Some(true));
        assert_eq!(
            report.installed_packages,
            [
                InstalledPackage { name: "xrdp-openrc".into(), version: "0.10.4-r0".into() },
                InstalledPackage { name: "xfce4".into(), version: "4.20.0".into() },
                InstalledPackage { name: "dbus-x11".into(), version: "1.16.2".into() },
                InstalledPackage { name: "pipewire-module-xrdp".into(), version: "0.4.0".into() },
            ]
        );
    }

    #[test]
    fn ignores_noise_and_unknown_fields_but_rejects_invalid_known_data() {
        let report = parse_inventory("motd\nSLD/1\tbegin\nSLD/1\tfield\thost\tnew_key\tvalue\nSLD/1\tend\n").unwrap();
        assert_eq!(report.os_id, None);
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tfield\trdp\tinstalled\tmaybe\nSLD/1\tend\n").is_err());
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tlistener\trdp\t*\t0\t-\t-\t-\nSLD/1\tend\n").is_err());
        assert!(parse_inventory("SLD/1\tbegin\nSLD/2\tfield\thost\tos_id\tubuntu\nSLD/1\tend\n").is_err());
    }

    #[test]
    fn percent_decodes_listener_owner_and_rejects_bad_escapes() {
        let report = parse_inventory("SLD/1\tbegin\nSLD/1\tlistener\tvnc\t127.0.0.1\t5901\tXtigervnc\t1\tuser%20name\nSLD/1\tend\n").unwrap();
        assert_eq!(report.vnc.listeners[0].owner.as_deref(), Some("user name"));
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tfield\thost\tuser\tbad%XZ\nSLD/1\tend\n").is_err());
    }

    #[test]
    fn rejects_oversized_report_and_duplicate_singleton() {
        assert!(parse_inventory(&"x".repeat(MAX_REPORT_BYTES + 1)).is_err());
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tfield\thost\tos_id\tubuntu\nSLD/1\tfield\thost\tos_id\tfedora\nSLD/1\tend\n").is_err());
    }

    #[test]
    fn derives_readiness_and_exposure_without_confusing_process_with_handshake() {
        let report = parse_inventory(SAMPLE).unwrap();
        assert_eq!(report.rdp.state(), ServiceState::RunningSystemd);
        assert_eq!(report.rdp.exposure(), Exposure::AllInterfaces);
        assert_eq!(report.vnc.state(), ServiceState::RunningManual);
        assert_eq!(report.vnc.exposure(), Exposure::AllInterfaces);
        assert_eq!(ServiceInventory::default().state(), ServiceState::Unknown);
        assert_eq!(ServiceInventory::default().exposure(), Exposure::Unknown);
        let ambiguous = ServiceInventory {
            installed: Some(true),
            unit_active: Some(false),
            listeners: report.rdp.listeners.clone(),
            ..Default::default()
        };
        assert_eq!(ambiguous.state(), ServiceState::Unknown);
    }

    #[test]
    fn derives_each_service_readiness_from_scan_and_handshake_evidence() {
        use super::Readiness;

        let mut report = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            init_system: Some(InitSystem::Systemd),
            ..Default::default()
        };
        report.rdp.installed = Some(false);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::NotInstalled);

        report.rdp.installed = Some(true);
        report.rdp.unit_present = Some(true);
        report.rdp.unit_active = Some(false);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::InstalledStopped);

        report.rdp.unit_failed = Some(true);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::Failed);

        report.rdp.unit_failed = Some(false);
        report.rdp.unit_active = Some(true);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::RunningSystemd);

        report.rdp.unit_active = Some(false);
        report.rdp.manual_process = Some(true);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::RunningManual);

        report.rdp_handshake = Some(Err("Connection timed out".into()));
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::RunningNotReachable);
        report.rdp_handshake = Some(Ok("X.224 negotiation succeeded".into()));
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::Ready);

        report.rdp.manual_process = None;
        report.rdp.installed = None;
        report.rdp.unit_present = None;
        report.rdp_handshake = Some(Ok("X.224 negotiation succeeded".into()));
        assert_eq!(
            report.readiness(DesktopProtocol::Rdp),
            Readiness::HandshakeSucceededUnconfirmed
        );

        report.rdp_handshake = Some(Err("Connection refused".into()));
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::NotReachable);

        report.rdp_handshake = None;
        report.init_system = Some(InitSystem::Unknown);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::LimitedDetection);

        report.init_system = Some(InitSystem::Systemd);
        assert_eq!(report.readiness(DesktopProtocol::Rdp), Readiness::Unknown);
        assert_eq!(
            ServiceInventoryReport::default().readiness(DesktopProtocol::Rdp),
            Readiness::LimitedDetection
        );
    }

    #[test]
    fn rejects_an_extra_non_loopback_listener() {
        let mut report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\trdp\tconfigured_loopback\t1\n",
            "SLD/1\tfield\trdp\tconfigured_port\t3389\n",
            "SLD/1\tfield\trdp\tunit_active\t1\n",
            "SLD/1\tlistener\trdp\t127.0.0.1\t3389\t-\t-\t-\n",
            "SLD/1\tfield\trdp\tlistener_scan_complete\t1\n",
            "SLD/1\tend\n",
        )).unwrap();
        assert!(report.rdp.has_configured_loopback_listener());
        report.rdp.listener_scan_complete = false;
        assert!(!report.rdp.has_configured_loopback_listener());
        report.rdp.listener_scan_complete = true;
        report.rdp.listeners[0].port = 3390;
        assert!(!report.rdp.has_configured_loopback_listener());
        report.rdp.listeners[0].port = 3389;
        let mut extra = report.rdp.listeners[0].clone();
        extra.address = "0.0.0.0".into();
        report.rdp.listeners.push(extra);
        assert!(!report.rdp.has_configured_loopback_listener());
    }

    #[test]
    fn parses_desktop_startup_file_evidence() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trdp_session_file\t1\n",
            "SLD/1\tfield\thost\tvnc_session_file\t1\n",
            "SLD/1\tfield\thost\tvnc_xstartup_xdg\t1\n",
            "SLD/1\tfield\thost\tvnc_managed_session_config\t1\n",
            "SLD/1\tfield\thost\tvnc_display_one_mapping\tother-user\n",
            "SLD/1\tend\n",
        )).unwrap();
        assert_eq!(report.rdp_session_file, Some(true));
        assert_eq!(report.vnc_session_file, Some(true));
        assert!(report.vnc_xstartup_xdg);
        assert!(report.vnc_managed_session_config);
        assert_eq!(report.vnc_display_one_mapping, Some(VncDisplayMapping::OtherUser));
        assert!(!report.vnc_xstartup_legacy);
    }

    #[test]
    fn parses_only_known_session_ownership_marker_modes() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trdp_session_owned\talpine-xinitrc\n",
            "SLD/1\tfield\thost\tvnc_session_owned\trpm-xdg\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.rdp_session_owned.as_deref(), Some("alpine-xinitrc"));
        assert_eq!(report.vnc_session_owned.as_deref(), Some("rpm-xdg"));
        assert!(parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\trdp_session_owned\t../session\n",
            "SLD/1\tend\n",
        ))
        .is_err());
    }

    #[test]
    fn parses_read_only_vnc_display_readiness_statuses() {
        let report = parse_inventory(concat!(
            "SLD/1\tbegin\n",
            "SLD/1\tfield\thost\tvnc_display_one_template_available\t1\n",
            "SLD/1\tfield\thost\tvnc_display_one_unit_present\t1\n",
            "SLD/1\tfield\thost\tvnc_display_one_unit_active\t0\n",
            "SLD/1\tfield\thost\tvnc_display_one_mapping\tssh-user\n",
            "SLD/1\tfield\thost\tvnc_password_file_status\tready\n",
            "SLD/1\tfield\thost\tvnc_localhost_config\tconfirmed\n",
            "SLD/1\tend\n",
        ))
        .unwrap();
        assert_eq!(report.vnc_display_one_template_available, Some(true));
        assert_eq!(report.vnc_display_one_unit_present, Some(true));
        assert_eq!(report.vnc_display_one_unit_active, Some(false));
        assert_eq!(report.vnc_display_one_mapping, Some(VncDisplayMapping::SshUser));
        assert_eq!(
            report.vnc_password_file_status,
            Some(VncPasswordFileStatus::Ready)
        );
        assert_eq!(
            report.vnc_localhost_config,
            Some(VncLocalhostConfig::Confirmed)
        );
    }

    #[test]
    fn parses_safe_password_and_localhost_config_states() {
        for (password, expected_password, localhost, expected_localhost) in [
            (
                "missing",
                VncPasswordFileStatus::Missing,
                "not-confirmed",
                VncLocalhostConfig::NotConfirmed,
            ),
            (
                "unsafe",
                VncPasswordFileStatus::Unsafe,
                "unknown",
                VncLocalhostConfig::Unknown,
            ),
        ] {
            let output = format!(
                "SLD/1\tbegin\nSLD/1\tfield\thost\tvnc_password_file_status\t{password}\nSLD/1\tfield\thost\tvnc_localhost_config\t{localhost}\nSLD/1\tend\n"
            );
            let report = parse_inventory(&output).unwrap();
            assert_eq!(report.vnc_password_file_status, Some(expected_password));
            assert_eq!(report.vnc_localhost_config, Some(expected_localhost));
        }
    }

    #[test]
    fn parses_missing_invalid_and_ambiguous_vnc_display_states() {
        for (value, expected) in [
            ("missing", VncDisplayMapping::Missing),
            ("invalid", VncDisplayMapping::Invalid),
            ("ambiguous", VncDisplayMapping::Ambiguous),
            ("unassigned", VncDisplayMapping::Unassigned),
            ("other-user", VncDisplayMapping::OtherUser),
        ] {
            let output = format!(
                "SLD/1\tbegin\nSLD/1\tfield\thost\tvnc_display_one_mapping\t{value}\nSLD/1\tend\n"
            );
            let report = parse_inventory(&output).unwrap();
            assert_eq!(report.vnc_display_one_mapping, Some(expected));
        }
    }

    #[test]
    fn permits_multiple_desktop_sessions_and_classifies_loopback() {
        let report = parse_inventory("SLD/1\tbegin\nSLD/1\tfield\thost\tdesktop_session\txfce\nSLD/1\tfield\thost\tdesktop_session\tgnome\nSLD/1\tlistener\trdp\t127.0.0.1\t3389\t-\t-\t-\nSLD/1\tend\n").unwrap();
        assert_eq!(report.desktop_sessions, ["xfce", "gnome"]);
        assert_eq!(report.rdp.exposure(), Exposure::LocalhostOnly);
        let unknown_listener = ServiceInventory {
            listeners: vec![Listener {
                address: "unknown".into(),
                port: 5901,
                process: None,
                pid: None,
                owner: None,
            }],
            ..Default::default()
        };
        assert_eq!(unknown_listener.exposure(), Exposure::Unknown);
    }

    #[test]
    fn parses_bind_variants_multiple_displays_and_rejects_truncated_records() {
        let report = parse_inventory("SLD/1\tbegin\nSLD/1\tfield\thost\tinit\tother\nSLD/1\tlistener\trdp\t[::]\t3389\t-\t-\t-\nSLD/1\tlistener\tvnc\t*\t5901\t-\t-\t-\nSLD/1\tlistener\tvnc\t192.0.2.10\t5902\tXtigervnc\t7\tuser\nSLD/1\tdisplay\tvnc\t:1\t5901\tuser\nSLD/1\tdisplay\tvnc\t:2\t5902\tuser\nSLD/1\tend\n").unwrap();
        assert_eq!(report.init_system, Some(InitSystem::Other));
        assert_eq!(report.rdp.exposure(), Exposure::AllInterfaces);
        assert_eq!(report.vnc.exposure(), Exposure::AllInterfaces);
        assert_eq!(report.vnc.listeners[1].address, "192.0.2.10");
        assert_eq!(report.vnc.displays.iter().map(|display| display.port).collect::<Vec<_>>(), [5901, 5902]);

        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tlistener\tvnc\t127.0.0.1\t5901\t-").is_err());
        assert!(parse_inventory("SLD/1\tbegin\nSLD/1\tlistener\tvnc\t127.0.0.1").is_err());

        let specific = ServiceInventory {
            listeners: vec![Listener {
                address: "192.0.2.10".into(),
                port: 5901,
                process: None,
                pid: None,
                owner: None,
            }],
            ..Default::default()
        };
        assert_eq!(specific.exposure(), Exposure::SpecificAddress("192.0.2.10".into()));
        let localhost = ServiceInventory {
            listeners: vec![Listener {
                address: "localhost".into(),
                port: 5901,
                process: None,
                pid: None,
                owner: None,
            }],
            ..Default::default()
        };
        assert_eq!(localhost.exposure(), Exposure::LocalhostOnly);
    }
}
