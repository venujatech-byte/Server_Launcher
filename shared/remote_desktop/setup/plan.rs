use std::borrow::Cow;
use super::model::{InitSystem, ServiceInventoryReport};
use super::super::credentials::DesktopProtocol;

pub(crate) const XRDP_NETWORK_START_WARNING: &str =
    "This starts XRDP with its existing network listener. Use Fix in Status to restrict access to the SSH tunnel.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Intent {
    Start,
    Stop,
    Restart,
    RestrictXrdp,
    InstallAndStart,
    InstallAudio,
    InstallVncClipboard,
    RemoveAudio,
    DisableWindowsRdp,
    InstallDesktop,
    RemoveDesktop,
    RemoveDesktopData,
    RemoveSession,
    GrantXrdpKeyAccess,
    EnableBuilderRepository,
    InstallEpelRelease,
    ConfigureSession,
    SetVncPassword,
    Uninstall,
    UninstallReset,
    RemoveUnusedAptDependencies,
    RestoreState,
}

impl Intent {
    pub(crate) fn changes_packages(self) -> bool {
        matches!(
            self,
            Self::InstallAndStart
                | Self::InstallAudio
                | Self::InstallVncClipboard
                | Self::RemoveAudio
                | Self::InstallDesktop
                | Self::RemoveDesktop
                | Self::RemoveDesktopData
                | Self::InstallEpelRelease
                | Self::Uninstall
                | Self::UninstallReset
                | Self::RemoveUnusedAptDependencies
        )
    }
}

pub(crate) const APT_DEPENDENCY_REMOVAL: &str = "Remove selected unused APT packages";

pub(crate) fn apt_dependency_removal(packages: &[String]) -> Option<ActionPlan> {
    if packages.is_empty() || packages.iter().any(|package| !super::exec::valid_apt_package_name(package)) {
        return None;
    }
    Some(ActionPlan {
        summary: APT_DEPENDENCY_REMOVAL,
        steps: vec![ActionStep {
            id: "uninstall",
            title: "Remove only the selected packages",
            command: format!(
                "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y {}",
                packages.join(" "),
            ).into(),
            effect: "Removes the approved unused packages and keeps their configuration.",
            needs_root: true,
            undo_note: "Reinstall individual packages if needed.",
        }],
        warnings: vec!["APT reports unused packages for the whole host. Only the explicitly selected packages will be removed, after a fresh APT preview.".into()],
    })
}

pub(crate) fn valid_vnc_password(password: &str) -> bool {
    (6..=8).contains(&password.len())
        && password.bytes().all(|byte| (b' '..=b'~').contains(&byte))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionStep {
    pub id: &'static str,
    pub title: &'static str,
    pub command: Cow<'static, str>,
    pub effect: &'static str,
    pub needs_root: bool,
    pub undo_note: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionPlan {
    pub summary: &'static str,
    pub steps: Vec<ActionStep>,
    pub warnings: Vec<String>,
}

pub(crate) fn build_plan(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    if super::manual::unsupported_enterprise_linux(report) {
        return Err("Unsupported version. See the manual guidance for GNOME Remote Desktop.");
    }
    if intent == Intent::UninstallReset {
        return reset_uninstall_plan(report, protocol);
    }
    if intent == Intent::InstallVncClipboard {
        return install_vnc_clipboard(report, protocol);
    }
    let registered_xrdp_removal = protocol == DesktopProtocol::Rdp
        && intent == Intent::Uninstall
        && matches!((report.os_id.as_deref(), report.package_manager.as_deref()),
            (Some("arch"), Some("pacman")) | (Some("amzn"), Some("dnf")))
        && report.installed_packages.iter().any(|package| package.name == "xrdp");
    if super::registry::protocol_manual_only(report, protocol) && !registered_xrdp_removal {
        return Err("This protocol is manual only for the detected OS release. See the manual instructions.");
    }
    if report.os_id.as_deref() == Some("windows") {
        return windows_service_plan(report, protocol, intent);
    }
    if super::registry::resolve(report) != super::registry::Release::Listed {
        return Err("This OS release is unsupported for automated actions. See the manual instructions.");
    }
    if intent.changes_packages() && report.package_scan_complete != Some(true) {
        return Err("The package inventory is incomplete. Scan again before changing packages.");
    }
    if intent == Intent::InstallAndStart && report.service(protocol).installed != Some(false) {
        return Err("Install is available only when the scan confirms this server is not installed.");
    }
    if matches!(intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) {
        return Err("Desktop removal requires detected packages and explicit confirmation.");
    }
    let fresh_ubuntu_xrdp = protocol == DesktopProtocol::Rdp
        && intent == Intent::InstallAndStart
        && report.os_id.as_deref() == Some("ubuntu")
        && report.package_manager.as_deref() == Some("apt")
        && report.init_system == Some(InitSystem::Systemd)
        && report.rdp.configured_loopback.is_none()
        && report.rdp.unit_present == Some(false)
        && report.rdp.listener_scan_complete
        && report.rdp.listeners.is_empty();
    if protocol == DesktopProtocol::Rdp
        && matches!(intent, Intent::InstallAndStart | Intent::InstallAudio | Intent::RemoveAudio)
        && report.rdp.configured_loopback != Some(true)
        && !fresh_ubuntu_xrdp
    {
        return Err("xrdp packages can start the server. Confirm a loopback-only xrdp configuration first or use the manual instructions.");
    }
    let default_ubuntu_listener = protocol == DesktopProtocol::Rdp
        && report.os_id.as_deref() == Some("ubuntu")
        && report.package_manager.as_deref() == Some("apt")
        && report.init_system == Some(InitSystem::Systemd)
        && report.rdp.configured_loopback == Some(false)
        && report.rdp.configured_port == Some(3389);
    if protocol == DesktopProtocol::Rdp
        && matches!(intent, Intent::Start | Intent::Restart)
        && report.rdp.configured_loopback != Some(true)
        && !default_ubuntu_listener
    {
        return Err("Confirm a loopback-only xrdp configuration before starting the service.");
    }
    if intent == Intent::RestrictXrdp {
        return restrict_xrdp(report, default_ubuntu_listener);
    }
    if protocol == DesktopProtocol::Rdp && intent == Intent::Uninstall && !report.rdp.listener_scan_complete {
        return Err("The XRDP listener scan did not complete. Scan again before removing the package.");
    }
    if protocol == DesktopProtocol::Vnc && intent == Intent::Uninstall {
        if let Some(steps) = vnc_uninstall_stop_steps(report) {
            let mut idle = report.clone();
            idle.vnc.manual_process = Some(false);
            idle.vnc.unit_active = Some(false);
            idle.vnc.unit_enabled = Some(false);
            idle.vnc.displays.clear();
            idle.vnc.listeners.clear();
            let mut plan = build_plan(&idle, protocol, intent)?;
            let stop_at = plan.steps.iter().take_while(|step| step.id == "rpm-removal-check").count();
            plan.steps.splice(stop_at..stop_at, steps);
            plan.warnings.extend(uninstall_warnings(report, protocol));
            return Ok(plan);
        }
    }
    let apt_systemd = matches!(report.os_id.as_deref(), Some("ubuntu" | "debian" | "kali"))
        && report.init_system == Some(InitSystem::Systemd);
    if intent == Intent::RemoveAudio {
        return remove_audio(report, protocol);
    }
    if intent == Intent::GrantXrdpKeyAccess {
        return grant_xrdp_key_access(report, protocol);
    }
    if intent == Intent::InstallEpelRelease {
        return install_epel_release(report);
    }
    if intent == Intent::EnableBuilderRepository {
        return enable_builder_repository(report);
    }
    if intent == Intent::InstallDesktop {
        return install_desktop(report);
    }
    if intent == Intent::RemoveSession {
        return remove_session(report, protocol);
    }
    if intent == Intent::ConfigureSession {
        return configure_session(report, protocol, apt_systemd);
    }
    if intent == Intent::SetVncPassword {
        return set_vnc_password(report, protocol, apt_systemd);
    }
    if protocol == DesktopProtocol::Vnc
        && matches!(intent, Intent::Start | Intent::Stop | Intent::Restart)
    {
        return systemd_vnc_lifecycle_plan(report, intent);
    }
    let rdp_lifecycle = protocol == DesktopProtocol::Rdp
        && matches!(intent, Intent::Start | Intent::Stop | Intent::Restart);
    if !apt_systemd
        && matches!(intent, Intent::InstallAndStart | Intent::Uninstall)
    {
        return linux_package_plan(report, protocol, intent);
    }
    if !apt_systemd && intent != Intent::InstallAudio {
        if !rdp_lifecycle || super::manual::linux_packages(report).is_none() {
            return Err("Use the manual steps for this distribution and action.");
        }
        if report.init_system == Some(InitSystem::OpenRc) {
            return openrc_xrdp_plan(report, intent);
        }
        if report.init_system != Some(InitSystem::Systemd) {
            return Err("This action requires a detected systemd or OpenRC service.");
        }
    }
    if intent == Intent::InstallAudio {
        return install_audio(report, protocol);
    }
    let apt_install = if intent == Intent::InstallAndStart {
        let packages = super::registry::apt_server_packages(report, protocol)
            .ok_or("No APT server recipe matches this release.")?;
        let clipboard = if protocol == DesktopProtocol::Vnc { " xclip" } else { "" };
        format!("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 --no-remove install -y {}{clipboard}", packages.join(" "))
    } else {
        String::new()
    };
    if protocol == DesktopProtocol::Vnc && intent == Intent::InstallAndStart {
        return install_apt_vnc(report, apt_install);
    }
    if protocol == DesktopProtocol::Vnc && intent == Intent::Uninstall {
        return uninstall_apt_vnc(report);
    }
    if protocol != DesktopProtocol::Rdp {
        return Err("Use manual TigerVNC instructions for this action and operating system.");
    }
    if matches!(intent, Intent::InstallAndStart | Intent::Uninstall)
        && report.package_manager.as_deref() != Some("apt")
    {
        return Err("Automated xrdp package actions require a detected APT package manager.");
    }

    xrdp_service_plan(report, intent, apt_install, fresh_ubuntu_xrdp, default_ubuntu_listener)
}

include!("plan/audio.rs");
include!("plan/desktop.rs");
include!("plan/linux_packages.rs");
include!("plan/repositories.rs");
include!("plan/restore.rs");
include!("plan/session.rs");
include!("plan/uninstall.rs");
include!("plan/vnc_clipboard.rs");
include!("plan/vnc_packages.rs");
include!("plan/vnc_service.rs");
include!("plan/windows.rs");
include!("plan/xrdp.rs");

include!("plan/tests.rs");
