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

pub(super) fn vnc_clipboard_package_command(report: &ServiceInventoryReport) -> Option<&'static str> {
    match report.package_manager.as_deref()? {
        "apt" => Some("sudo apt-get --no-remove install -y xclip"),
        "dnf" => Some("sudo dnf -y install xclip"),
        "yum" => Some("sudo yum -y install xclip"),
        "zypper" => Some("sudo zypper --non-interactive install --no-recommends --no-force-resolution xclip"),
        "pacman" => Some("sudo pacman -S --needed --noconfirm xclip"),
        "apk" => Some("sudo apk add xclip"),
        _ => None,
    }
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
        if protocol != DesktopProtocol::Vnc
            || report.os_id.as_deref() == Some("windows")
            || super::registry::resolve(report) != super::registry::Release::Listed
            || report.package_scan_complete != Some(true)
            || report.installed_packages.iter().any(|package| package.name == "xclip")
        {
            return Err("Scan a supported VNC host with xclip missing to install clipboard image support.");
        }
        let command = vnc_clipboard_package_command(report).ok_or("Use the manual steps to install xclip.")?;
        return Ok(ActionPlan {
            summary: "Install VNC clipboard image support",
            steps: vec![ActionStep {
                id: "install",
                title: "Install xclip",
                command: Cow::Borrowed(command),
                effect: "Installs the X11 clipboard tool used to share images over SSH.",
                needs_root: true,
                undo_note: "The tool can be removed separately with the package manager.",
            }],
            warnings: vec![],
        });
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
        if !default_ubuntu_listener
            || report.rdp.installed != Some(true)
            || report.rdp.unit_present != Some(true)
            || report.rdp.unit_active != Some(true)
        {
            return Err("Automatic restriction requires a running Ubuntu XRDP service with the default port setting.");
        }
        return Ok(ActionPlan {
            summary: "Limit XRDP to localhost",
            steps: vec![
                ActionStep {
                    id: "bind-xrdp",
                    title: "Limit XRDP to localhost",
                    command: Cow::Borrowed("sudo setup-bind-existing-ubuntu-xrdp"),
                    effect: "Backs up xrdp.ini and changes the default port setting to 127.0.0.1:3389.",
                    needs_root: true,
                    undo_note: "The previous configuration is saved as xrdp.ini.server-launcher-before-loopback.",
                },
                ActionStep {
                    id: "restart",
                    title: "Restart XRDP to apply the listener change",
                    command: Cow::Borrowed("sudo systemctl restart xrdp.service"),
                    effect: "Applies the loopback configuration.",
                    needs_root: true,
                    undo_note: "Reconnect through the SSH tunnel.",
                },
            ],
            warnings: vec!["This may disconnect active RDP sessions. Connect through the SSH tunnel after the change.".into()],
        });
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
        let package = match report.xrdp_audio_package.as_deref() {
            Some(package @ ("pipewire-module-xrdp" | "pulseaudio-module-xrdp"))
                if protocol == DesktopProtocol::Rdp
                    && matches!(report.package_manager.as_deref(), Some("apt" | "dnf" | "yum"))
                    && report.xrdp_audio_installed == Some(true) => package,
            _ => return Err("Scan again to identify a single installed RDP audio package."),
        };
        let steps = if report.package_manager.as_deref() == Some("apt") {
            vec![ActionStep {
                id: "uninstall",
                title: "Remove the selected xrdp audio package",
                command: format!("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y {package}").into(),
                effect: "Removes the selected audio package if APT confirms it is the only change.",
                needs_root: true,
                undo_note: "Reinstall the module from the same repository if needed.",
            }]
        } else {
            vec![
                ActionStep {
                    id: "rpm-removal-check",
                    title: "Check single-package audio removal",
                    command: format!("sudo rpm -e --test {package}").into(),
                    effect: "Checks that RPM can remove only the selected audio module.",
                    needs_root: true,
                    undo_note: "The test transaction does not remove packages.",
                },
                ActionStep {
                    id: "uninstall",
                    title: "Remove the selected xrdp audio package",
                    command: format!("sudo rpm -e {package}").into(),
                    effect: "Removes only the selected audio module package.",
                    needs_root: true,
                    undo_note: "Reinstall the module from the same repository if needed.",
                },
            ]
        };
        return Ok(ActionPlan {
            summary: "Uninstall xrdp audio",
            steps,
            warnings: vec![format!("The {package} package may have been installed outside Server Launcher. Confirm that you want to remove it. New RDP sessions may have no audio.")],
        });
    }
    if intent == Intent::GrantXrdpKeyAccess {
        if protocol != DesktopProtocol::Rdp
            || super::registry::apt_server_packages(report, DesktopProtocol::Rdp).is_none()
            || report.rdp.installed != Some(true)
            || report.xrdp_ssl_cert_member != Some(false)
        {
            return Err("Requires a listed APT target with the packaged XRDP key and missing ssl-cert membership.");
        }
        return Ok(ActionPlan {
            summary: "Grant XRDP access to ssl-cert keys",
            steps: vec![ActionStep {
                id: "grant-xrdp-key-access",
                title: "Add xrdp to ssl-cert",
                command: Cow::Borrowed("sudo adduser xrdp ssl-cert"),
                effect: "Grants the XRDP service account access to keys readable by the ssl-cert group.",
                needs_root: true,
                undo_note: "Use sudo deluser xrdp ssl-cert to revoke membership. Restart the service to apply the change.",
            }],
            warnings: vec!["Experimental. This grants access to all keys readable by ssl-cert. Restart XRDP separately after saving session work.".into()],
        });
    }
    if intent == Intent::InstallEpelRelease {
        let major = report.os_version.as_deref().and_then(|version| version.split('.').next());
        let distro = report.os_id.as_deref();
        let centos = distro == Some("centos");
        let (builder, repository, epel_id, packages) = match (distro, major) {
            (Some("almalinux" | "rocky"), Some("8")) => ("powertools", "extras", "epel", "epel-release"),
            (Some("almalinux" | "rocky"), Some("9")) => ("crb", "extras", "epel", "epel-release"),
            (Some("centos"), Some("9")) => ("crb", "extras-common", "epel", "epel-release epel-next-release"),
            (Some("ol"), Some("8")) => ("ol8_codeready_builder", "ol8_baseos_latest", "ol8_developer_EPEL", "oracle-epel-release-el8"),
            (Some("ol"), Some("9")) => ("ol9_codeready_builder", "ol9_baseos_latest", "ol9_developer_EPEL", "oracle-epel-release-el9"),
            _ => return Err("Use the manual EPEL instructions for this release."),
        };
        if report.package_manager.as_deref() != Some("dnf")
            || report.epel_release_installed != Some(false)
            || (centos && report.epel_next_release_installed != Some(false))
            || !report.enabled_extra_repositories.as_deref().is_some_and(|repos| {
                let mut ids = repos.split(", ");
                !ids.clone().any(|id| id == epel_id || id == "epel" || (centos && id == "epel-next")) && ids.any(|id| id == builder)
            })
        {
            return Err("Requires a listed host with its builder repository enabled and the EPEL release packages absent.");
        }
        let mut steps = vec![ActionStep {
            id: "install",
            title: "Install the EPEL release packages",
            command: format!("sudo dnf -y --repo={repository} --setopt={repository}.gpgcheck=1 install {packages}").into(),
            effect: "Installs signed repository configuration for future EPEL package transactions.",
            needs_root: true,
            undo_note: "Review packages installed from EPEL before disabling its repository.",
        }];
        if distro == Some("ol") {
            steps.push(ActionStep {
                id: "enable-epel",
                title: "Enable Oracle developer EPEL",
                command: format!("sudo dnf config-manager --enable {epel_id}").into(),
                effect: "Enables the Oracle developer EPEL repository from the installed package.",
                needs_root: true,
                undo_note: "Review packages installed from EPEL before disabling its repository.",
            });
        }
        return Ok(ActionPlan {
            summary: "Install the EPEL release package",
            steps,
            warnings: vec!["Experimental. Confirm the configured package source is the distribution's official signed repository.".into()],
        });
    }
    if intent == Intent::EnableBuilderRepository {
        if report.package_manager.as_deref() != Some("dnf")
            || super::registry::resolve(report) != super::registry::Release::Listed
        {
            return Err("Use the distribution's manual repository instructions.");
        }
        let major = report.os_version.as_deref().and_then(|version| version.split('.').next());
        let (repo, flag) = match (report.os_id.as_deref(), major, report.disabled_builder_repo.as_deref()) {
            (Some("almalinux" | "rocky"), Some("8"), Some("powertools")) => ("powertools", "--set-enabled"),
            (Some("almalinux" | "rocky" | "centos"), Some("9"), Some("crb")) => ("crb", "--set-enabled"),
            (Some("ol"), Some("8"), Some("ol8_codeready_builder")) => ("ol8_codeready_builder", "--enable"),
            (Some("ol"), Some("9"), Some("ol9_codeready_builder")) => ("ol9_codeready_builder", "--enable"),
            _ => return Err("The scan did not confirm that the expected builder repository is configured and disabled."),
        };
        return Ok(ActionPlan {
            summary: "Enable builder repository",
            steps: vec![ActionStep {
                id: "enable-builder-repo",
                title: "Enable the detected builder repository",
                command: format!("sudo dnf config-manager {flag} {repo}").into(),
                effect: "Enables the distribution repository for future DNF transactions.",
                needs_root: true,
                undo_note: "Review dependent packages before disabling the repository again.",
            }],
            warnings: vec!["Experimental. The DNF config-manager plugin must already be installed.".into()],
        });
    }
    if intent == Intent::InstallDesktop {
        if report.package_scan_complete != Some(true) {
            return Err("The package inventory is incomplete. Scan again before installing the desktop.");
        }
        if report.has_xfce_session() {
            return Err("An XFCE desktop session is already available.");
        }
        let dnf_program = match (report.os_id.as_deref(), report.package_manager.as_deref()) {
            (Some("fedora"), Some("dnf")) => Some("dnf5"),
            (Some("almalinux" | "rocky" | "centos" | "ol"), Some("dnf")) => Some("dnf"),
            (Some("almalinux" | "rocky" | "centos" | "ol"), Some("yum")) => Some("yum"),
            _ => None,
        };
        if let Some(program) = dnf_program.filter(|_| super::registry::resolve(report) == super::registry::Release::Listed) {
            let group = match report.dnf_xfce_group.as_deref() {
                Some("xfce-desktop-environment") if program == "dnf5" => "xfce-desktop-environment",
                Some("xfce-desktop") => "xfce-desktop",
                _ => return Err("The scan could not find an XFCE group in the package manager cache. See Manual steps."),
            };
            return Ok(ActionPlan {
                summary: "Install XFCE desktop",
                steps: vec![ActionStep {
                    id: "install",
                    title: "Install the discovered XFCE group",
                    command: format!("sudo {program} -y group install {group}").into(),
                    effect: "Installs XFCE using the configured repositories.",
                    needs_root: true,
                    undo_note: "Review the package manager transaction history before removing desktop packages.",
                }],
                warnings: vec!["Experimental. Installing the XFCE group can require significant disk space.".into()],
            });
        }
        let package = super::registry::xfce_package(report)
            .ok_or("Use the manual XFCE instructions for this distribution.")?;
        if report.package_manager.as_deref() == Some("apk") {
            if report.init_system != Some(InitSystem::OpenRc) {
                return Err("The Alpine XFCE recipe requires detected OpenRC.");
            }
            return Ok(alpine_install_plan("Install Alpine XFCE desktop", &format!("{package} dbus-x11")));
        }
        if report.package_manager.as_deref() == Some("pacman") {
            return Ok(ActionPlan {
                summary: "Install Arch XFCE desktop",
                steps: vec![ActionStep {
                    id: "install",
                    title: "Install the XFCE package group",
                    command: format!("sudo pacman -S --needed --noconfirm extra/{package}").into(),
                    effect: "Installs the XFCE group from the configured Extra repository using the existing package database.",
                    needs_root: true,
                    undo_note: "Review pacman's transaction log before removing any desktop packages.",
                }],
                warnings: vec!["Experimental. Run a full Arch system update separately if the host is out of date. This action does not configure or start a desktop session.".into()],
            });
        }
        if report.package_manager.as_deref() == Some("zypper") {
            let command = "sudo zypper --non-interactive install --no-force-resolution --type pattern";
            return Ok(ActionPlan {
                summary: "Install openSUSE XFCE desktop",
                steps: vec![
                    ActionStep {
                        id: "desktop-preview",
                        title: "Check the XFCE pattern transaction",
                        command: format!("{command} --dry-run {package}").into(),
                        effect: "Checks dependency resolution using the configured repositories.",
                        needs_root: true,
                        undo_note: "The dry run does not install packages.",
                    },
                    ActionStep {
                        id: "install",
                        title: "Install the XFCE pattern",
                        command: format!("{command} {package}").into(),
                        effect: "Installs the XFCE pattern using the configured repositories.",
                        needs_root: true,
                        undo_note: "Review the zypper transaction history before removing desktop packages.",
                    },
                ],
                warnings: vec!["Experimental. This installs desktop packages. Remote session setup is a separate action.".into()],
            });
        }
        return Ok(ActionPlan {
            summary: "Install XFCE desktop",
            steps: vec![ActionStep {
                id: "install",
                title: "Install XFCE and D-Bus support",
                command: format!("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 --no-remove install -y {package} dbus-x11").into(),
                effect: "Installs XFCE from configured APT repositories. Aborts if APT requires package removal.",
                needs_root: true,
                undo_note: "Review the package manager transaction history before removing desktop packages.",
            }],
            warnings: vec!["Experimental. A desktop install can require significant disk space. It does not start or configure a remote session.".into()],
        });
    }
    if intent == Intent::RemoveSession {
        if !matches!(report.uid, Some(uid) if uid >= 1000) {
            return Err("Session-file removal requires the regular SSH user's account.");
        }
        let (summary, title, command) = match protocol {
            DesktopProtocol::Rdp => match report.rdp_session_owned.as_deref() {
                Some(mode @ ("debian" | "el" | "suse" | "alpine-xsession" | "alpine-xinitrc")) => {
                    let command_mode = if mode.starts_with("alpine-") { "alpine" } else { mode };
                    ("Remove owned XRDP session file", "Remove unchanged XRDP session file", format!("remove-rdp-xsession {command_mode}"))
                }
                _ => return Err("No unchanged Server Launcher-owned XRDP session file is recorded."),
            },
            DesktopProtocol::Vnc => match report.vnc_session_owned.as_deref() {
                Some(mode @ ("legacy" | "xdg" | "fedora" | "rpm-legacy" | "rpm-xdg")) => {
                    ("Remove owned TigerVNC session files", "Remove unchanged TigerVNC session files", format!("remove-vnc-xstartup {mode}"))
                }
                _ => return Err("No unchanged Server Launcher-owned TigerVNC session files are recorded."),
            },
        };
        return Ok(ActionPlan {
            summary,
            steps: vec![ActionStep {
                id: "remove-session",
                title,
                command: Cow::Owned(command),
                effect: "Removes only session files with a matching Server Launcher ownership marker and exact generated contents. User-edited files are preserved.",
                needs_root: false,
                undo_note: "Review the installation instructions to recreate the session files if needed.",
            }],
            warnings: vec!["The removal script checks every recorded file before deleting any of them. A changed or missing file stops removal without deleting the others.".into()],
        });
    }
    if intent == Intent::ConfigureSession {
        if protocol == DesktopProtocol::Vnc {
            let rpm_mode = vnc_session_config_mode(report);
            let (command, title) = match (report.os_id.as_deref(), report.os_version.as_deref()) {
                (Some("fedora"), _) if rpm_mode == Some("fedora") => ("setup-vnc-xstartup fedora", "Create ~/.config/tigervnc/config"),
                (_, _) if rpm_mode == Some("rpm-legacy") => ("setup-vnc-xstartup rpm-legacy", "Create ~/.vnc/config"),
                (_, _) if rpm_mode == Some("rpm-xdg") => ("setup-vnc-xstartup rpm-xdg", "Create ~/.config/tigervnc/config"),
                (Some("debian"), Some("12")) | (Some("ubuntu"), Some("22.04" | "24.04")) => ("setup-vnc-xstartup legacy", "Create ~/.vnc/xstartup"),
                (Some("debian"), Some("13")) | (Some("ubuntu"), Some("26.04")) => ("setup-vnc-xstartup xdg", "Create ~/.config/tigervnc/xstartup"),
                (Some("kali"), _) if report.vnc.version.as_deref() == Some("1.16.2+dfsg-1") => {
                    ("setup-vnc-xstartup xdg", "Create ~/.config/tigervnc/xstartup")
                }
                _ => return Err("Use manual instructions for this TigerVNC startup path."),
            };
            if !(apt_systemd || rpm_mode.is_some()) || report.vnc.installed != Some(true)
                || !matches!(report.uid, Some(uid) if uid >= 1000)
                || report.vnc_session_file != Some(false)
                || !report.has_xfce_session()
            {
                return Err("Requires XFCE and TigerVNC for a regular SSH user without a detected startup file.");
            }
            let mut steps = vec![ActionStep {
                id: "vnc-xstartup",
                title,
                command: Cow::Borrowed(command),
                effect: if rpm_mode.is_some() {
                    "Creates a new TigerVNC user configuration requesting XFCE and localhost."
                } else {
                    "Creates a version-specific TigerVNC config requesting localhost and an executable XFCE startup file for the SSH user."
                },
                needs_root: false,
                undo_note: "Review the generated TigerVNC config and startup file, then remove only files still matching the generated contents.",
            }];
            let mut warnings = vec!["Experimental. Review mandatory settings and service overrides before starting TigerVNC. Verify the next session through the SSH tunnel.".into()];
            if matches!(
                report.os_id.as_deref(),
                Some("debian" | "ubuntu" | "fedora" | "almalinux" | "rocky" | "centos" | "ol" | "arch")
            ) {
                match report.vnc_display_one_mapping {
                    Some(super::model::VncDisplayMapping::SshUser) => {}
                    Some(super::model::VncDisplayMapping::Missing | super::model::VncDisplayMapping::Unassigned)
                        if report.vnc_display_one_template_available == Some(true) =>
                    {
                        steps.insert(0, ActionStep {
                            id: "vnc-display-one-mapping",
                            title: "Map TigerVNC display :1 to the SSH user",
                            command: Cow::Borrowed("setup-vnc-display-one-mapping"),
                            effect: "Assigns free display :1 to the SSH user, preserving other mappings and backing up the existing file.",
                            needs_root: true,
                            undo_note: "Remove only the generated :1 mapping after confirming no TigerVNC service depends on it.",
                        });
                        warnings.push("An existing /etc/tigervnc/vncserver.users is backed up beside the original as .server-launcher-vnc-map-backup.*. The action refuses occupied or unsafe mappings.".into());
                    }
                    _ => {
                        return Err("The existing TigerVNC display mapping is not confirmed for this SSH user. Review /etc/tigervnc/vncserver.users manually.");
                    }
                }
            }
            return Ok(ActionPlan {
                summary: "Configure TigerVNC XFCE startup",
                steps,
                warnings,
            });
        }
        let rpm_systemd = super::manual::rpm_rdp_packages(report).is_some()
            && report.init_system == Some(InitSystem::Systemd);
        let suse_systemd = matches!(report.os_id.as_deref(), Some("opensuse-leap" | "opensuse-tumbleweed"))
            && report.package_manager.as_deref() == Some("zypper")
            && report.init_system == Some(InitSystem::Systemd)
            && super::registry::resolve(report) == super::registry::Release::Listed;
        let alpine_openrc = report.os_id.as_deref() == Some("alpine")
            && report.package_manager.as_deref() == Some("apk")
            && report.init_system == Some(InitSystem::OpenRc)
            && super::registry::resolve(report) == super::registry::Release::Listed;
        if (!(apt_systemd
            && super::registry::apt_server_packages(report, DesktopProtocol::Rdp).is_some())
            && !rpm_systemd
            && !suse_systemd
            && !alpine_openrc)
            || protocol != DesktopProtocol::Rdp
            || report.rdp.installed != Some(true)
            || !matches!(report.uid, Some(uid) if uid != 0)
            || report.rdp_session_file != Some(false)
            || !report.has_xfce_session()
        {
            return Err("Requires a supported APT, RPM, openSUSE or Alpine target with XFCE, xrdp, and a regular SSH user without an existing startup file.");
        }
        let (command, title) = if rpm_systemd {
            ("setup-rdp-xsession el", "Create the SSH user's ~/.Xclients")
        } else if suse_systemd {
            ("setup-rdp-xsession suse", "Create the SSH user's ~/.xsession")
        } else if alpine_openrc {
            ("setup-rdp-xsession alpine", "Configure the SSH user's XFCE session")
        } else {
            ("setup-rdp-xsession debian", "Create the SSH user's ~/.xsession")
        };
        return Ok(ActionPlan {
            summary: "Configure XFCE startup",
            steps: vec![ActionStep {
                id: "rdp-xsession",
                title,
                command: Cow::Borrowed(command),
                effect: "Creates an XFCE startup script for the SSH user only after confirming the installed xrdp session handoff and no existing X session file.",
                needs_root: false,
                undo_note: "Review the generated startup file and remove it manually only if it is unchanged.",
            }],
            warnings: vec![if alpine_openrc {
                "Experimental. The installed xrdp and xinit scripts must explicitly confirm the per-user session handoff; otherwise this action stops and manual setup is required.".into()
            } else if rpm_systemd {
                "Experimental. The installed Xsession may also use ~/.Xclients for other X11 logins. Review the installed handoff before consent.".into()
            } else if suse_systemd {
                "Experimental. openSUSE's Xsession may also use ~/.xsession for other X11 logins. The action verifies the installed handler before creating it.".into()
            } else {
                "Experimental. Other X11 logins for this user may also use ~/.xsession.".into()
            }],
        });
    }
    if intent == Intent::SetVncPassword {
        let apt_release = matches!(
            (report.os_id.as_deref(), report.os_version.as_deref()),
            (Some("debian"), Some("12" | "13"))
                | (Some("ubuntu"), Some("22.04" | "24.04" | "26.04"))
        );
        let rpm_mode = vnc_session_config_mode(report);
        let rpm_ready = rpm_mode.is_some() && report.vnc_managed_session_config;
        if protocol != DesktopProtocol::Vnc
            || !((apt_release
                && apt_systemd
                && report.package_manager.as_deref() == Some("apt"))
                || rpm_ready)
            || report.vnc.installed != Some(true)
            || report.vnc_session_file != Some(true)
            || report.vnc_password_file_status != Some(super::model::VncPasswordFileStatus::Missing)
            || !matches!(report.uid, Some(uid) if uid >= 1000)
        {
            return Err("Requires an installed TigerVNC server, managed session configuration, and a missing password file for a regular user on a listed Debian, Ubuntu, Fedora, Enterprise Linux, or Alpine 3.24 host with TigerVNC 1.16 or newer.");
        }
        let mode = if let Some(rpm_mode) = rpm_mode {
            if rpm_mode == "rpm-legacy" { "legacy" } else { "xdg" }
        } else {
            match (report.os_id.as_deref(), report.os_version.as_deref()) {
                (Some("debian"), Some("12"))
                | (Some("ubuntu"), Some("22.04" | "24.04")) => "legacy",
                (Some("debian"), Some("13")) | (Some("ubuntu"), Some("26.04")) => "xdg",
                _ => unreachable!(),
            }
        };
        return Ok(ActionPlan {
            summary: "Set the TigerVNC password",
            steps: vec![ActionStep {
                id: "vnc-password",
                title: "Create the SSH user's TigerVNC password file",
                command: format!("setup-vnc-password {mode}").into(),
                effect: "Stores TigerVNC's obfuscated password output in the SSH user's private password file without replacing an existing file.",
                needs_root: false,
                undo_note: "Use the TigerVNC password tool to replace this credential; remove the password file only after stopping the user's sessions.",
            }],
            warnings: vec!["TigerVNC authentication uses at most eight password characters and its stored value is obfuscated, not encrypted. The password is sent only through SSH stdin and is never saved by Server Launcher.".into()],
        });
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
        if protocol != DesktopProtocol::Rdp
            || report.rdp.installed != Some(true)
            || !matches!(report.package_manager.as_deref(), Some("apt" | "dnf" | "yum"))
            || report.init_system != Some(InitSystem::Systemd)
            || report.xrdp_audio_installed != Some(false)
        {
            return Err("Audio installation requires a detected xrdp server and an available matching audio module.");
        }
        if !report.uid.is_some_and(|uid| uid != 0) || report.rdp_session_file != Some(true) {
            return Err("Automatic audio installation requires a configured XRDP session for the regular SSH user. See Manual steps for other desktop users.");
        }
        if report.audio_stack.is_none() {
            return Err("The SSH user's active sound server could not be identified. Check the intended XRDP session in Manual steps.");
        }
        let command = match (report.audio_stack.as_deref(), report.xrdp_audio_candidate.as_deref()) {
            (Some("PipeWire"), Some("pipewire-module-xrdp")) => "pipewire-module-xrdp",
            (Some("PulseAudio"), Some("pulseaudio-module-xrdp")) => "pulseaudio-module-xrdp",
            _ => return Err("No supported audio module is available from the host's configured repositories."),
        };
        let command = match report.package_manager.as_deref() {
            Some("apt") => Cow::Owned(format!("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 --no-remove install -y {command}")),
            Some("dnf") => Cow::Owned(format!("sudo dnf -y install {command}")),
            Some("yum") => Cow::Owned(format!("sudo yum -y install {command}")),
            _ => return Err("Use the manual RDP audio instructions for this package manager."),
        };
        return Ok(ActionPlan {
            summary: "Install xrdp audio",
            steps: vec![ActionStep {
                id: "install",
                title: "Install the xrdp session audio module",
                command,
                effect: "Installs the matching sound module. It loads in a new xrdp desktop login.",
                needs_root: true,
                undo_note: "Remove the audio module manually if it is no longer needed.",
            }],
            warnings: vec![
                "The scan checked the SSH user's sound server. Confirm that the intended XRDP desktop uses the same sound server before running this action.".into(),
                "Save open work, sign out, and start a new xrdp login to load the module and test playback.".into(),
            ],
        });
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
        if report.package_manager.as_deref() != Some("apt") {
            return Err("Automated TigerVNC installation requires a detected APT package manager.");
        }
        return Ok(ActionPlan {
            summary: "Install TigerVNC",
            steps: vec![
                ActionStep {
                    id: "package-index",
                    title: "Update package index",
                    command: Cow::Borrowed("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 update"),
                    effect: "Refreshes package metadata; uses noninteractive mode and waits up to 60 seconds for APT locks.",
                    needs_root: true,
                    undo_note: "No automatic undo is needed.",
                },
                ActionStep {
                    id: "install",
                    title: "Install TigerVNC",
                    command: Cow::Owned(apt_install),
                    effect: "Installs TigerVNC, SSH audio tools, and xclip for clipboard image sharing. Set the VNC password and start the session separately.",
                    needs_root: true,
                    undo_note: "Package removal is not part of automatic undo.",
                },
            ],
            warnings: vec![
                "After installation, rescan and configure the TigerVNC session. Use Set password to create this user's credential before starting the service.".into(),
            ],
        });
    }
    if protocol == DesktopProtocol::Vnc && intent == Intent::Uninstall {
        if report.package_manager.as_deref() != Some("apt") {
            return Err("Automated TigerVNC uninstall requires a detected APT package manager.");
        }
        if report.vnc.installed != Some(true) {
            return Err("TigerVNC installation is not confirmed. Scan again or use the manual steps.");
        }
        let disable_managed_display = report.vnc_only_enabled_apt_display_one
            && report.vnc.unit_enabled == Some(true)
            && matches!(report.os_id.as_deref(), Some("debian" | "ubuntu"))
            && report.vnc_display_one_mapping == Some(super::model::VncDisplayMapping::SshUser)
            && report.vnc_display_one_unit_present == Some(true)
            && report.vnc_display_one_unit_active == Some(false);
        if !report.vnc.listener_scan_complete
            || report.vnc.manual_process != Some(false)
            || !report.vnc.displays.is_empty()
            || !report.vnc.listeners.is_empty()
            || !(report.vnc.unit_present == Some(false)
                || (report.vnc.unit_active == Some(false)
                    && (report.vnc.unit_enabled == Some(false) || disable_managed_display)))
        {
            return Err("Stop TigerVNC sessions and disable any unmanaged TigerVNC units before removing the package. Then scan again.");
        }
        let mut steps = Vec::new();
        if disable_managed_display {
            steps.push(ActionStep {
                id: "disable-vnc",
                title: "Disable the mapped TigerVNC display :1 service",
                command: Cow::Borrowed("sudo systemctl disable tigervncserver@:1.service"),
                effect: "Disables the confirmed SSH user's display :1 at boot.",
                needs_root: true,
                undo_note: "Re-enable the display manually if needed.",
            });
        }
        let warnings = uninstall_warnings(report, DesktopProtocol::Vnc);
        steps.push(ActionStep {
            id: "uninstall",
            title: "Uninstall TigerVNC",
            command: Cow::Borrowed("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y tigervnc-standalone-server"),
            effect: "Removes the TigerVNC standalone server package and preserves its configuration.",
            needs_root: true,
            undo_note: "Reinstall with apt-get install tigervnc-standalone-server.",
        });
        return Ok(ActionPlan {
            summary: "Uninstall TigerVNC",
            steps,
            warnings,
        });
    }
    if protocol != DesktopProtocol::Rdp {
        return Err("Use manual TigerVNC instructions for this action and operating system.");
    }
    if matches!(intent, Intent::InstallAndStart | Intent::Uninstall)
        && report.package_manager.as_deref() != Some("apt")
    {
        return Err("Automated xrdp package actions require a detected APT package manager.");
    }

    let apt_install = if fresh_ubuntu_xrdp {
        apt_install.replacen("sudo ", "sudo setup-fresh-ubuntu-xrdp ", 1)
    } else {
        apt_install
    };
    let (summary, commands): (
        &'static str,
        &[(&'static str, &'static str, &str, &'static str)],
    ) = match intent {
        Intent::Start => (
            "Start xrdp",
            &[(
                "start",
                "Start xrdp",
                "sudo systemctl start xrdp.service",
                "Starts xrdp now; boot behavior is unchanged.",
            )],
        ),
        Intent::Stop => (
            "Stop xrdp",
            &[(
                "stop",
                "Stop xrdp",
                "sudo systemctl stop xrdp.service",
                "Stops xrdp now; it remains enabled or disabled as before.",
            )],
        ),
        Intent::Restart => (
            "Restart xrdp",
            &[(
                "restart",
                "Restart xrdp",
                "sudo systemctl restart xrdp.service",
                "Restarts xrdp now; active remote desktop sessions may disconnect.",
            )],
        ),
        Intent::Uninstall => {
            if report.rdp.installed != Some(true) {
                return Err("xrdp is not confirmed installed. Scan again before removing it.");
            }
            let mut steps = xrdp_systemd_uninstall_steps(report)?;
            steps.push(ActionStep {
                id: "uninstall",
                title: "Uninstall xrdp",
                command: Cow::Borrowed("sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y xrdp"),
                effect: "Removes the xrdp package and preserves its configuration; waits up to 60 seconds for APT locks.",
                needs_root: true,
                undo_note: "Reinstall xrdp with apt-get if needed.",
            });
            return Ok(ActionPlan {
                summary: "Uninstall xrdp",
                steps,
                warnings: uninstall_warnings(report, DesktopProtocol::Rdp),
            });
        }
        Intent::UninstallReset => return Err("Use the reviewed reset planner."),
        Intent::RemoveUnusedAptDependencies => return Err("Use the explicit APT dependency selection."),
        Intent::InstallAndStart => (
            "Install and start xrdp",
            &[
                (
                    "package-index",
                    "Update package index",
                    "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 update",
                    "Refreshes package metadata; uses noninteractive mode and waits up to 60 seconds for APT locks.",
                ),
                (
                    "install",
                    "Install xrdp",
                    apt_install.as_str(),
                    if fresh_ubuntu_xrdp {
                        "Experimental. Blocks XRDP startup while installing the packages. The guard remains in place until loopback configuration succeeds."
                    } else {
                        "Installs xrdp, its Xorg backend and D-Bus support without prompts; waits up to 60 seconds for APT locks. Automatic undo does not remove packages."
                    },
                ),
                (
                    "start",
                    "Start xrdp",
                    "sudo systemctl start xrdp.service",
                    "Starts xrdp now; boot behavior is unchanged.",
                ),
                (
                    "enable",
                    "Enable xrdp at boot",
                    "sudo systemctl enable xrdp.service",
                    "Enables xrdp for future boots; this step does not start it.",
                ),
            ],
        ),
        Intent::RestrictXrdp => return Err("Use the XRDP listener planner."),
        Intent::RestoreState => return Err("Use the reviewed restore-state planner."),
        Intent::InstallAudio | Intent::RemoveAudio => return Err("Use the xrdp audio planner."),
        Intent::InstallVncClipboard => return Err("Use the VNC clipboard planner."),
        Intent::ConfigureSession | Intent::RemoveSession => return Err("Use the session planner."),
        Intent::SetVncPassword => return Err("Use the TigerVNC password planner."),
        Intent::EnableBuilderRepository | Intent::InstallEpelRelease => return Err("Use the repository planner."),
        Intent::GrantXrdpKeyAccess => return Err("Use the XRDP key access planner."),
        Intent::InstallDesktop | Intent::RemoveDesktop | Intent::RemoveDesktopData => return Err("Use the desktop planner."),
        Intent::DisableWindowsRdp => return Err("Use the Windows RDP planner."),
    };

    if intent != Intent::InstallAndStart && report.rdp.installed != Some(true) {
        return Err("xrdp is not confirmed installed; use the install plan or manual instructions.");
    }
    if intent != Intent::InstallAndStart && report.rdp.unit_present != Some(true) {
        return Err("The xrdp systemd units are not confirmed installed; use manual instructions.");
    }

    let mut steps: Vec<_> = commands
        .iter()
        .map(|(id, title, command, effect)| ActionStep {
            id,
            title,
            command: Cow::Owned((*command).to_owned()),
            effect,
            needs_root: true,
            undo_note: match *id {
                "start" | "restart" => "The service can be stopped again.",
                "enable" => "The service can be disabled again.",
                "install" => "Package removal is not part of automatic undo.",
                _ => "No automatic undo is needed.",
            },
        })
        .collect();
    if matches!(intent, Intent::Start | Intent::Restart)
        && report.xrdp_sesman_unit_present == Some(true)
    {
        let restart = intent == Intent::Restart;
        steps.insert(0, ActionStep {
            id: "sesman",
            title: if restart { "Restart the XRDP session manager" } else { "Start the XRDP session manager" },
            command: Cow::Borrowed(if restart {
                "sudo systemctl restart xrdp-sesman.service"
            } else {
                "sudo systemctl start xrdp-sesman.service"
            }),
            effect: "Manages the session manager before the XRDP daemon.",
            needs_root: true,
            undo_note: "Review both services after the action.",
        });
    }
    if intent == Intent::Stop {
        if report.xrdp_sesman_unit_present == Some(true) {
            steps.push(ActionStep {
                id: "stop-sesman",
                title: "Stop the XRDP session manager",
                command: Cow::Borrowed("sudo systemctl stop xrdp-sesman.service"),
                effect: "Stops the session manager after the RDP listener.",
                needs_root: true,
                undo_note: "Start XRDP to accept new desktop logins.",
            });
        }
        steps.push(ActionStep {
            id: "end-xrdp-sessions",
            title: "End remaining XRDP desktop sessions",
            command: Cow::Borrowed("sudo setup-end-xrdp-sessions"),
            effect: "Ends active or disconnected logins that systemd identifies as XRDP sessions.",
            needs_root: true,
            undo_note: "Ended sessions cannot be restored. Users must sign in again.",
        });
    }
    if fresh_ubuntu_xrdp {
        steps.insert(2, ActionStep {
            id: "bind-xrdp",
            title: "Configure the new XRDP listener for loopback",
            command: Cow::Borrowed("sudo setup-bind-ubuntu-xrdp"),
            effect: "Backs up the package config and sets 127.0.0.1:3389 before releasing the startup guard.",
            needs_root: true,
            undo_note: "Review the backup before changing the listener.",
        });
    }
    Ok(ActionPlan {
        summary,
        steps,
        warnings: [
            (intent == Intent::Stop)
                .then_some("This signs out XRDP users. Unsaved work in their remote desktops may be lost."),
            (default_ubuntu_listener && matches!(intent, Intent::Start | Intent::Restart))
                .then_some(XRDP_NETWORK_START_WARNING),
            (report.uid == Some(0))
                .then_some("SSH is connected as root; commands do not need sudo in that session."),
            report
                .desktop_sessions
                .is_empty()
                .then_some("No X11 desktop session was detected. A successful RDP login may show a blank screen."),
        ]
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .collect(),
    })
}

pub(crate) fn build_desktop_removal_plan(
    report: &ServiceInventoryReport,
    packages: &[String],
    delete_data: bool,
) -> Result<ActionPlan, &'static str> {
    let delete_settings = ActionStep {
        id: "delete-xfce-data",
        title: "Delete the SSH user’s XFCE settings",
        command: Cow::Borrowed("setup-delete-xfce-data"),
        effect: "Deletes only this regular user’s default XFCE settings directory after validating its path and ownership.",
        needs_root: false,
        undo_note: "Restore a backup to recover preferences, panels and shortcuts.",
    };
    if delete_data && !matches!(report.uid, Some(uid) if uid >= 1000) {
        return Err("Connect as the regular XFCE desktop user to delete that user's settings.");
    }
    if delete_data && packages.is_empty()
        && super::registry::resolve(report) == super::registry::Release::Listed
        && report.xfce_removal_verified()
        && report.xfce_settings_present == Some(true)
    {
        return Ok(ActionPlan {
            summary: "Delete leftover XFCE settings",
            steps: vec![delete_settings],
            warnings: vec!["This permanently deletes the SSH user’s XFCE preferences. Back them up if needed.".into()],
        });
    }
    if super::registry::resolve(report) != super::registry::Release::Listed
        || report.package_scan_complete != Some(true)
        || packages.is_empty()
        || packages.iter().any(|package| {
            !super::model::XFCE_REMOVAL_PACKAGES.contains(&package.as_str())
                || !report.installed_packages.iter().any(|installed| installed.name == *package)
        })
    {
        return Err("Automatic removal needs a listed release and a complete scan that identifies installed XFCE packages.");
    }
    let manager = report.package_manager.as_deref();
    let command = match manager {
        Some("apt") => "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y",
        Some("dnf" | "yum" | "zypper") => "sudo rpm -e",
        Some("pacman") => "sudo pacman -R --noconfirm",
        Some("apk") if packages.first().is_some_and(|package| package == "xfce4") => "sudo apk --no-network del",
        _ => return Err("Use the manual XFCE removal instructions for this package manager or installation."),
    };
    if [&report.rdp, &report.vnc].iter().any(|service| {
        !service.listener_scan_complete
            || !service.listeners.is_empty()
            || !service.displays.is_empty()
            || service.manual_process == Some(true)
            || !(service.unit_active == Some(false)
                || (service.unit_present == Some(false) && service.unit_active.is_none()))
    }) || (report.init_system == Some(InitSystem::Systemd) && report.xrdp_sesman_unit_active != Some(false))
    {
        return Err("Stop both remote desktop services and sessions, then scan again before removing XFCE.");
    }
    let targets = packages.join(" ");
    let mut steps = vec![ActionStep {
        id: "check-xfce-sessions",
        title: "Check that XFCE sessions are logged out",
        command: Cow::Borrowed("sudo setup-check-xfce-sessions"),
        effect: "Blocks removal when a running XFCE session is detected.",
        needs_root: true,
        undo_note: "This check does not change the host.",
    }];
    if matches!(manager, Some("dnf" | "yum" | "zypper")) {
        steps.push(ActionStep {
            id: "rpm-removal-check",
            title: "Preview the exact XFCE RPM removal",
            command: format!("sudo rpm -e --test {targets}").into(),
            effect: "Checks dependencies without removing packages.",
            needs_root: true,
            undo_note: "The test transaction does not change the host.",
        });
    }
    if manager == Some("pacman") {
        steps.push(ActionStep {
            id: "pacman-removal-check",
            title: "Preview XFCE removal",
            command: format!("sudo pacman -R --print {targets}").into(),
            effect: "Shows the planned packages without removing them.",
            needs_root: true,
            undo_note: "The preview does not change the host.",
        });
    }
    steps.push(ActionStep {
        id: "uninstall",
        title: "Remove the detected XFCE packages",
        command: format!("{command} {targets}").into(),
        effect: "Removes the reviewed XFCE packages without requesting autoremove or deleting user settings.",
        needs_root: true,
        undo_note: "Reinstall the packages if you need XFCE again.",
    });
    if delete_data {
        steps.push(delete_settings);
    }
    Ok(ActionPlan {
        summary: if delete_data { "Uninstall XFCE & Delete Data" } else { "Uninstall XFCE" },
        steps,
        warnings: vec!["The listed packages may have been installed outside Server Launcher. Removing XFCE can make local and remote desktop sessions unusable.".into()],
    })
}

pub(crate) fn with_xfce_sign_out(mut plan: ActionPlan) -> ActionPlan {
    plan.steps.insert(0, ActionStep {
        id: "sign-out-xfce",
        title: "Sign out confirmed graphical XFCE sessions",
        command: Cow::Borrowed("sudo setup-sign-out-xfce"),
        effect: "Ends confirmed XFCE graphical sessions registered with systemd-logind. SSH sessions stay connected. Unsaved desktop work may be lost.",
        needs_root: true,
        undo_note: "Users can sign in again if a desktop remains installed.",
    });
    plan.warnings.push("Save work in every XFCE desktop before confirming. Uninstall stops if any XFCE session cannot be signed out safely.".into());
    plan
}

fn vnc_uninstall_stop_steps(report: &ServiceInventoryReport) -> Option<Vec<ActionStep>> {
    use super::model::VncDisplayMapping;

    let service = &report.vnc;
    if !service.listener_scan_complete || service.installed != Some(true)
        || (service.manual_process != Some(true) && service.unit_active != Some(true))
    {
        return None;
    }
    let owner = report.user.as_deref()?;
    if service.displays.is_empty()
        || service.displays.iter().any(|display| display.user.as_deref() != Some(owner))
        || service.listeners.iter().any(|listener| {
            !service.displays.iter().any(|display| display.port == listener.port)
                || listener.owner.as_deref().is_some_and(|user| user != owner)
                || listener.process.as_deref().is_some_and(|name| !matches!(name, "Xtigervnc" | "Xvnc"))
        })
    {
        return None;
    }
    let apt = report.package_manager.as_deref() == Some("apt");
    if service.unit_active == Some(true) {
        if report.init_system != Some(InitSystem::Systemd)
            || report.vnc_display_one_unit_active != Some(true)
            || report.vnc_display_one_template_available != Some(true)
            || report.vnc_display_one_mapping != Some(VncDisplayMapping::SshUser)
            || service.displays.len() != 1
            || service.displays[0].display != ":1"
        {
            return None;
        }
        let unit = if matches!(report.os_id.as_deref(), Some("debian" | "ubuntu")) {
            "tigervncserver@:1.service"
        } else {
            "vncserver@:1.service"
        };
        let action = if service.unit_enabled == Some(true) {
            "disable --now"
        } else if service.unit_enabled == Some(false) {
            "stop"
        } else {
            return None;
        };
        return Some(vec![ActionStep {
            id: "stop-vnc-for-uninstall",
            title: "Stop the mapped TigerVNC service",
            command: format!("sudo systemctl {action} {unit}").into(),
            effect: "Disconnects the SSH user's mapped display :1 before removal. The app rescans before removing packages.",
            needs_root: true,
            undo_note: "Use the service manager to set up and restart the display if needed.",
        }]);
    }
    if service.manual_process != Some(true)
        || !matches!(report.uid, Some(uid) if uid >= 1000)
        || !(service.unit_present == Some(false)
            || (service.unit_active == Some(false) && service.unit_enabled == Some(false)))
    {
        return None;
    }
    let wrapper = if apt { "tigervncserver" } else { "vncserver" };
    let mut displays = std::collections::BTreeSet::new();
    for display in &service.displays {
        let number = display.display.strip_prefix(':')?.parse::<u16>().ok()?;
        if number > 59535 {
            return None;
        }
        displays.insert(number);
    }
    Some(displays.into_iter().map(|display| ActionStep {
        id: "stop-vnc-for-uninstall",
        title: "Stop the SSH user's TigerVNC session",
        command: format!("stop-vnc-for-uninstall {wrapper} {display}").into(),
        effect: "Disconnects this VNC display as its owner. The app rescans before removing packages.",
        needs_root: false,
        undo_note: "Start a new session if needed.",
    }).collect())
}

fn reset_uninstall_plan(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Result<ActionPlan, &'static str> {
    if report.os_id.as_deref() == Some("windows") {
        return Err("Use the Windows or vendor instructions for configuration cleanup.");
    }
    let mut plan = build_plan(report, protocol, Intent::Uninstall)?;
    plan.summary = match protocol {
        DesktopProtocol::Rdp => "Uninstall & Delete Data XRDP",
        DesktopProtocol::Vnc => "Uninstall & Delete Data TigerVNC",
    };
    let apt = report.package_manager.as_deref() == Some("apt");
    if apt {
        let step = plan.steps.iter_mut().find(|step| step.id == "uninstall")
            .ok_or("The uninstall plan does not contain a package removal.")?;
        step.command = step.command.replacen(" remove -y ", " purge -y ", 1).into();
        step.title = "Purge the server package";
        step.effect = "Removes the selected server package and its package-managed configuration.";
        plan.warnings.push("APT purge permanently removes the selected package’s configuration. Back up settings you want to keep.".into());
    }
    if apt && protocol == DesktopProtocol::Rdp {
        plan.steps.push(ActionStep {
            id: "reset-xrdp",
            title: "Remove the verified XRDP startup guard",
            command: Cow::Borrowed("sudo setup-reset-xrdp"),
            effect: "Verifies the package purge and removes the unchanged Server Launcher startup guard, if present.",
            needs_root: true,
            undo_note: "Custom overrides and backups are preserved.",
        });
    }
    if let Ok(session) = build_plan(report, protocol, Intent::RemoveSession) {
        plan.steps.extend(session.steps);
    }
    if protocol == DesktopProtocol::Vnc
        && report.vnc_password_file_status == Some(super::model::VncPasswordFileStatus::Ready)
        && matches!(report.uid, Some(uid) if uid >= 1000)
    {
        let mode = match (report.os_id.as_deref(), report.os_version.as_deref(), vnc_session_config_mode(report)) {
            (_, _, Some("rpm-legacy")) | (Some("debian"), Some("12"), _) |
                (Some("ubuntu"), Some("22.04" | "24.04"), _) => Some("legacy"),
            (_, _, Some(_)) | (Some("debian"), Some("13"), _) |
                (Some("ubuntu"), Some("26.04"), _) => Some("xdg"),
            _ => None,
        };
        if let Some(mode) = mode {
            plan.steps.push(ActionStep {
                id: "remove-vnc-password",
                title: "Delete the SSH user’s TigerVNC password file",
                command: format!("remove-vnc-password {mode}").into(),
                effect: "Deletes the inspected owner-only TigerVNC password file for this SSH user.",
                needs_root: false,
                undo_note: "A new TigerVNC password must be set before reconnecting.",
            });
        }
    }
    if !apt && plan.steps.last().is_none_or(|step| step.id == "uninstall") {
        plan.warnings.push("The scan found no verified residual files. Only the selected package will be removed.".into());
    }
    Ok(plan)
}

pub(in crate::remote_desktop) fn vnc_session_config_mode(
    report: &ServiceInventoryReport,
) -> Option<&'static str> {
    if super::registry::resolve(report) != super::registry::Release::Listed {
        return None;
    }
    if report.os_id.as_deref() == Some("alpine")
        && report.package_manager.as_deref() == Some("apk")
        && report.init_system == Some(InitSystem::OpenRc)
    {
        let mut version = report.vnc.version.as_deref()?.split(|character: char| {
            !character.is_ascii_digit()
        });
        let major = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
        let minor = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
        return (major > 1 || (major == 1 && minor >= 16)).then_some("rpm-xdg");
    }
    if report.init_system != Some(InitSystem::Systemd) {
        return None;
    }
    if report.os_id.as_deref() == Some("fedora")
        && report.package_manager.as_deref() == Some("dnf")
    {
        return Some("fedora");
    }
    if report.os_id.as_deref() == Some("arch")
        && report.package_manager.as_deref() == Some("pacman")
    {
        let mut version = report.vnc.version.as_deref()?.split(|character: char| {
            !character.is_ascii_digit()
        });
        let major = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
        let minor = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
        return (major > 1 || (major == 1 && minor >= 14)).then_some("rpm-xdg");
    }
    if !matches!(
        report.os_id.as_deref(),
        Some("almalinux" | "rocky" | "centos" | "ol")
    ) || !matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
    {
        return None;
    }
    let mut version = report.vnc.version.as_deref()?.split(|character: char| {
        !character.is_ascii_digit()
    });
    let major = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
    let minor = version.find(|part| !part.is_empty())?.parse::<u32>().ok()?;
    Some(if major > 1 || (major == 1 && minor >= 14) {
        "rpm-xdg"
    } else {
        "rpm-legacy"
    })
}

fn systemd_vnc_lifecycle_plan(
    report: &ServiceInventoryReport,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    let debian_ubuntu = matches!(report.os_id.as_deref(), Some("debian" | "ubuntu"))
        && super::registry::resolve(report) == super::registry::Release::Listed
        && report.package_manager.as_deref() == Some("apt");
    let rpm_mode = vnc_session_config_mode(report);
    if !(debian_ubuntu || rpm_mode.is_some())
        || report.init_system != Some(InitSystem::Systemd)
        || report.vnc.installed != Some(true)
        || report.vnc_display_one_template_available != Some(true)
        || report.vnc_display_one_unit_present != Some(true)
        || !report.vnc.listener_scan_complete
        || report.vnc_display_one_mapping != Some(super::model::VncDisplayMapping::SshUser)
        || !matches!(report.uid, Some(uid) if uid >= 1000)
    {
        return Err("TigerVNC lifecycle requires a listed supported Linux host and a confirmed display :1 unit mapped to the regular SSH user. Scan again or use the manual steps.");
    }

    if intent == Intent::Stop && report.vnc_display_one_unit_active == Some(true) {
        return Ok(vnc_display_one_plan(
            if rpm_mode.is_some() {
                "vncserver@:1.service"
            } else {
                "tigervncserver@:1.service"
            },
            "stop",
            "Stop TigerVNC display :1",
            "Stops only the mapped SSH user's TigerVNC display :1.",
        ));
    }

    let vnc_startup_ready = if rpm_mode.is_some() {
        report.vnc_managed_session_config
    } else {
        match (report.os_id.as_deref(), report.os_version.as_deref()) {
            (Some("debian"), Some("12")) | (Some("ubuntu"), Some("22.04" | "24.04")) => {
                report.vnc_xstartup_legacy
            }
            (Some("debian"), Some("13")) | (Some("ubuntu"), Some("26.04")) => {
                report.vnc_xstartup_xdg
            }
            _ => false,
        }
    };
    if report.vnc.manual_process != Some(false)
        || report.vnc_password_file_status != Some(super::model::VncPasswordFileStatus::Ready)
        || report.vnc_localhost_config != Some(super::model::VncLocalhostConfig::Confirmed)
        || !vnc_startup_ready
        || !report.has_xfce_session()
    {
        return Err("Starting TigerVNC requires a confirmed password file, XFCE startup, localhost configuration, and no unmanaged VNC process. Scan again or use the manual steps.");
    }

    let (verb, title, effect) = match intent {
        Intent::Start
            if report.vnc_display_one_unit_active == Some(false)
                && report.vnc.displays.is_empty()
                && !report
                    .vnc
                    .listeners
                    .iter()
                    .any(|listener| listener.port == 5901) =>
        {
            (
                "start",
                "Start TigerVNC display :1",
                "Starts the mapped SSH user's TigerVNC display :1, which the scan confirmed is configured for localhost only.",
            )
        }
        Intent::Restart
            if report.vnc_display_one_unit_active == Some(true)
                && report.vnc_localhost_config == Some(super::model::VncLocalhostConfig::Confirmed)
                && report.vnc.exposure() == super::model::Exposure::LocalhostOnly =>
        {
            (
                "restart",
                "Restart TigerVNC display :1",
                "Restarts only the mapped SSH user's TigerVNC display :1.",
            )
        }
        Intent::Start => {
            return Err("TigerVNC display :1 is already running, its port is occupied, or its status is unknown. Scan again before starting it.");
        }
        Intent::Stop | Intent::Restart => {
            return Err("TigerVNC display :1 is not confirmed running on localhost. Scan again before this action.");
        }
        _ => return Err("Unsupported TigerVNC lifecycle action."),
    };

    Ok(vnc_display_one_plan(
        if rpm_mode.is_some() {
            "vncserver@:1.service"
        } else {
            "tigervncserver@:1.service"
        },
        verb,
        title,
        effect,
    ))
}

fn vnc_display_one_plan(
    unit: &'static str,
    verb: &'static str,
    title: &'static str,
    effect: &'static str,
) -> ActionPlan {
    ActionPlan {
        summary: title,
        steps: vec![ActionStep {
            id: "vnc-display-one-service",
            title,
            command: Cow::Owned(format!("sudo systemctl {verb} {unit}")),
            effect,
            needs_root: true,
            undo_note: "Use the service manager to restore the previous display state. Restarting or stopping disconnects the active VNC session.",
        }],
        warnings: vec![
            "Experimental. This controls only display :1 and relies on the installed distribution TigerVNC unit. Stopping or restarting disconnects its VNC session; verify access through the SSH tunnel after starting.".into(),
        ],
    }
}

pub(super) fn windows_vnc_service(name: &str) -> Option<&'static str> {
    ["tvnserver", "uvnc_service", "vncserver", "winvnc", "TigerVNC"]
        .into_iter()
        .find(|supported| supported.eq_ignore_ascii_case(name))
}

fn windows_service_plan(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    if super::registry::resolve(report) != super::registry::Release::Listed {
        return Err("This Windows release is unsupported for automated actions. See the manual instructions.");
    }
    if intent == Intent::DisableWindowsRdp {
        if protocol != DesktopProtocol::Rdp
            || super::registry::resolve(report) != super::registry::Release::Listed
            || report.windows_home_edition != Some(false)
            || report.windows_admin != Some(true)
            || report.rdp.connection_enabled != Some(true)
            || report.rdp.unit_present != Some(true)
        {
            return Err("Requires enabled Windows Remote Desktop on a listed edition and an elevated SSH account.");
        }
        return Ok(ActionPlan {
            summary: "Disable Windows Remote Desktop",
            steps: vec![ActionStep {
                id: "disable-windows-rdp",
                title: "Disable Remote Desktop and stop TermService",
                command: Cow::Borrowed("setup-windows-rdp-disable"),
                effect: "Sets fDenyTSConnections to 1, stops TermService, and disables its startup. A policy-managed setting is left to the administrator.",
                needs_root: false,
                undo_note: "Use Windows Remote Desktop settings to re-enable access after reviewing network restrictions.",
            }],
            warnings: vec!["Experimental. Active Remote Desktop sessions may disconnect. Review the impact before running.".into()],
        });
    }
    let service = report.service(protocol);
    if report.windows_admin != Some(true) || service.installed != Some(true) {
        return Err("Review the Windows manual steps. Automation requires an installed service and an elevated SSH session.");
    }
    let name = match protocol {
        DesktopProtocol::Rdp if intent == Intent::Stop => "TermService",
        DesktopProtocol::Rdp => return Err("Starting Windows Remote Desktop is manual. Review tunnel-only access in Manual steps."),
        DesktopProtocol::Vnc => service.windows_service.as_deref()
            .and_then(windows_vnc_service)
            .ok_or("A single supported Windows VNC service must be identified.")?,
    };
    let (id, title, effect) = match intent {
        Intent::Start => ("start", "Start Windows service", "Starts the detected Windows service."),
        Intent::Stop => ("stop", "Stop Windows service", "Stops the detected Windows service and may disconnect active sessions."),
        Intent::Restart => ("restart", "Restart Windows service", "Restarts the detected Windows service and may disconnect active sessions."),
        _ => return Err("Use Windows settings or the vendor installer for this operation."),
    };
    Ok(ActionPlan {
        summary: title,
        steps: vec![ActionStep {
            id,
            title,
            command: Cow::Owned(format!("windows-service {id} {name}")),
            effect,
            needs_root: false,
            undo_note: "Use the reviewed service controls to change its state again.",
        }],
        warnings: vec!["Review the service configuration and listener exposure before starting it.".into()],
    })
}

fn alpine_install_plan(summary: &'static str, packages: &str) -> ActionPlan {
    let prefix = format!("sudo {}", super::registry::ALPINE_APK_PREFIX);
    ActionPlan {
        summary,
        steps: vec![
            ActionStep {
                id: "package-index",
                title: "Check Alpine package availability",
                command: format!("{prefix} --simulate add {packages}").into(),
                effect: "Checks dependency resolution using the official stable repositories.",
                needs_root: true,
                undo_note: "This simulation does not install packages.",
            },
            ActionStep {
                id: "install",
                title: summary,
                command: format!("{prefix} add {packages}").into(),
                effect: "Uses official Alpine 3.24 Main and Community for this transaction only.",
                needs_root: true,
                undo_note: "Review package ownership before removing installed packages.",
            },
        ],
        warnings: vec!["Experimental. This uses Alpine Community without modifying the host repository configuration. It does not configure or start a remote session.".into()],
    }
}

fn xrdp_systemd_uninstall_steps(
    report: &ServiceInventoryReport,
) -> Result<Vec<ActionStep>, &'static str> {
    let rdp = &report.rdp;
    let sesman = (
        report.xrdp_sesman_unit_present,
        report.xrdp_sesman_unit_active,
        report.xrdp_sesman_unit_enabled,
    );
    if rdp.unit_present.is_none()
        || rdp.unit_active.is_none()
        || rdp.unit_enabled.is_none()
        || sesman.0.is_none()
        || sesman.1.is_none()
        || sesman.2.is_none()
        || rdp.manual_process == Some(true)
        || (rdp.unit_active == Some(false) && !rdp.listeners.is_empty())
        || (sesman.1 == Some(false) && !rdp.listeners.is_empty())
    {
        return Err("Could not confirm xrdp and session-manager process and service state. Rescan and review active sessions before removing the package.");
    }
    let units = [
        (
            "xrdp.service",
            rdp.unit_present,
            rdp.unit_active,
            rdp.unit_enabled,
        ),
        (
            "xrdp-sesman.service",
            sesman.0,
            sesman.1,
            sesman.2,
        ),
    ];
    let mut steps = Vec::new();
    for (unit, present, active, enabled) in units {
        if present == Some(false) && (active != Some(false) || enabled != Some(false)) {
            return Err(
                "A missing xrdp unit has an unknown or inconsistent state. Rescan before uninstalling.",
            );
        }
        if present == Some(true) && (active.is_none() || enabled.is_none()) {
            return Err(
                "Could not confirm an installed xrdp unit state. Rescan before uninstalling.",
            );
        }
        if active == Some(true) {
            steps.push(ActionStep {
                id: if unit == "xrdp.service" {
                    "stop-xrdp"
                } else {
                    "stop-sesman"
                },
                title: if unit == "xrdp.service" {
                    "Stop xrdp"
                } else {
                    "Stop xrdp session manager"
                },
                command: format!("sudo systemctl stop {unit}").into(),
                effect: if unit == "xrdp.service" {
                    "Stops the RDP listener. Active sessions may disconnect."
                } else {
                    "Stops xrdp session processes. Active sessions may disconnect."
                },
                needs_root: true,
                undo_note: if unit == "xrdp.service" {
                    "Start xrdp again if needed."
                } else {
                    "Start the xrdp session manager again if needed."
                },
            });
        }
    }
    for (unit, present, _, enabled) in units {
        if present == Some(true) && enabled == Some(true) {
            steps.push(ActionStep {
                id: if unit == "xrdp.service" {
                    "disable-xrdp"
                } else {
                    "disable-sesman"
                },
                title: if unit == "xrdp.service" {
                    "Disable xrdp at boot"
                } else {
                    "Disable xrdp session manager at boot"
                },
                command: format!("sudo systemctl disable {unit}").into(),
                effect: if unit == "xrdp.service" {
                    "Disables the RDP listener before package removal."
                } else {
                    "Disables the session manager before package removal."
                },
                needs_root: true,
                undo_note: if unit == "xrdp.service" {
                    "Enable xrdp again if needed."
                } else {
                    "Enable the xrdp session manager again if needed."
                },
            });
        }
    }
    Ok(steps)
}

fn linux_package_plan(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    let (rdp, vnc, _) = super::manual::linux_packages(report)
        .ok_or("No supported package profile matches this distribution and package manager.")?;
    let package = match protocol {
        DesktopProtocol::Vnc if intent == Intent::Uninstall
            && matches!(report.package_manager.as_deref(), Some("dnf" | "yum")) =>
        {
            let mut confirmed = ["tigervnc-server", "tigervnc-x11-server", "tigervnc-server-minimal"]
                .into_iter()
                .filter(|package| report.installed_packages.iter().any(|entry| entry.name == *package));
            let package = confirmed.next().unwrap_or(vnc);
            if confirmed.next().is_some() {
                return Err("Multiple TigerVNC server packages were detected. Review their dependencies in the manual uninstall instructions.");
            }
            package
        }
        DesktopProtocol::Rdp if intent == Intent::Uninstall && rdp.is_none()
            && matches!((report.os_id.as_deref(), report.package_manager.as_deref()),
                (Some("arch"), Some("pacman")) | (Some("amzn"), Some("dnf")))
            && report.installed_packages.iter().any(|package| package.name == "xrdp") => "xrdp",
        DesktopProtocol::Rdp => rdp.ok_or("Use the manual instructions for this xrdp package.")?,
        DesktopProtocol::Vnc => vnc,
    };
    if report.os_id.as_deref() == Some("ol")
        && protocol == DesktopProtocol::Rdp
        && matches!(intent, Intent::InstallAndStart)
    {
        let expected = match report.os_version.as_deref().and_then(|version| version.split('.').next()) {
            Some("8") => "ol8_developer_EPEL",
            Some("9") => "ol9_developer_EPEL",
            _ => return Err("Use the manual instructions for this Oracle Linux release."),
        };
        if !report.enabled_extra_repositories.as_deref()
            .is_some_and(|repos| repos.split(", ").any(|repo| repo == expected))
        {
            return Err("Enable the release-specific Oracle developer EPEL repository and scan again.");
        }
    }
    let service = report.service(protocol);
    match (intent, service.installed) {
        (Intent::InstallAndStart, Some(false)) | (Intent::Uninstall, Some(true)) => {}
        _ => return Err("Scan again to confirm the package state before changing it."),
    }
    let opensuse_vnc = protocol == DesktopProtocol::Vnc
        && matches!(report.os_id.as_deref(), Some("opensuse-leap" | "opensuse-tumbleweed"))
        && report.package_manager.as_deref() == Some("zypper")
        && report.init_system == Some(InitSystem::Systemd)
        && super::registry::resolve(report) == super::registry::Release::Listed;
    if opensuse_vnc {
        match intent {
            Intent::InstallAndStart => {
                let mut warnings = vec!["Experimental. Review the Zypper transaction for Xvnc and the SSH audio tools. Configure the openSUSE session and service manually.".into()];
                if report.os_id.as_deref() == Some("opensuse-tumbleweed") {
                    warnings.push("Tumbleweed is rolling; package availability and transaction effects depend on the host's configured repository snapshot.".into());
                }
                return Ok(ActionPlan {
                    summary: "Install openSUSE Xvnc server package",
                    steps: vec![
                        ActionStep {
                            id: "package-preview",
                            title: "Preview the Xvnc package transaction",
                            command: format!("sudo zypper --non-interactive install --no-recommends --no-force-resolution --dry-run {package} pulseaudio-utils xclip").into(),
                            effect: "Checks the configured repository and dependency solution without installing packages.",
                            needs_root: true,
                            undo_note: "The dry run does not change installed packages.",
                        },
                        ActionStep {
                            id: "install",
                            title: "Install the Xvnc server package",
                            command: format!("sudo zypper --non-interactive install --no-recommends --no-force-resolution {package} pulseaudio-utils xclip").into(),
                            effect: "Installs Xvnc, SSH audio tools, and xclip for clipboard image sharing.",
                            needs_root: true,
                            undo_note: "Review the package transaction before using the explicit Uninstall action.",
                        },
                    ],
                    warnings,
                });
            }
            Intent::Uninstall => {
                if report.package_scan_complete != Some(true)
                    || !report.installed_packages.iter().any(|installed| installed.name == package)
                    || !service.listener_scan_complete
                    || !service.listeners.is_empty()
                    || !service.displays.is_empty()
                    || service.manual_process != Some(false)
                    || !(service.unit_present == Some(false)
                        || (service.unit_present == Some(true)
                            && service.unit_active == Some(false)
                            && service.unit_enabled == Some(false)))
                {
                    return Err("Removal requires a complete package and listener scan, no VNC process or display, and no active or enabled VNC unit. Stop sessions and rescan.");
                }
                return Ok(ActionPlan {
                    summary: "Uninstall openSUSE Xvnc server package",
                    steps: vec![
                        ActionStep {
                            id: "rpm-removal-check",
                            title: "Check single-package removal",
                            command: format!("sudo rpm -e --test {package}").into(),
                            effect: "Checks whether RPM can remove only the selected Xvnc package before any removal occurs.",
                            needs_root: true,
                            undo_note: "The test transaction does not remove packages.",
                        },
                        ActionStep {
                            id: "uninstall",
                            title: "Remove the Xvnc server package",
                            command: format!("sudo rpm -e {package}").into(),
                            effect: "Removes only the selected package; RPM refuses if another installed package requires it.",
                            needs_root: true,
                            undo_note: "Reinstall the Xvnc package from the configured repositories if needed.",
                        },
                    ],
                    warnings: uninstall_warnings(report, DesktopProtocol::Vnc),
                });
            }
            _ => return Err("Configure and manage openSUSE VNC sessions and services manually."),
        }
    }
    if report.os_id.as_deref() == Some("alpine") && intent == Intent::InstallAndStart {
        if report.init_system != Some(InitSystem::OpenRc) {
            return Err("The Alpine remote desktop package recipe requires OpenRC.");
        }
        let mut packages = super::registry::apk_server_packages(report, protocol)
            .ok_or("The registry has no pinned stable Alpine package recipe for this component.")?
            .join(" ");
        if protocol == DesktopProtocol::Vnc {
            packages.push_str(" pulseaudio-utils xclip");
        }
        return Ok(alpine_install_plan(
            match protocol {
                DesktopProtocol::Rdp => "Install Alpine XRDP",
                DesktopProtocol::Vnc => "Install Alpine TigerVNC",
            },
            &packages,
        ));
    }
    if intent == Intent::Uninstall {
        if protocol == DesktopProtocol::Vnc
            && (!service.listener_scan_complete
                || !service.listeners.is_empty()
                || !service.displays.is_empty()
                || service.manual_process != Some(false)
                || !(service.unit_present == Some(false)
                    || (service.unit_active == Some(false)
                        && service.unit_enabled == Some(false))))
        {
            return Err("Stop VNC sessions and disable its service before removing the package. Then rescan.");
        }
        if protocol == DesktopProtocol::Rdp
            && report.init_system == Some(InitSystem::Systemd)
        {
            xrdp_systemd_uninstall_steps(report)?;
        }
        if protocol == DesktopProtocol::Rdp
            && report.init_system == Some(InitSystem::OpenRc)
            && (service.unit_present.is_none()
                || service.unit_active.is_none()
                || service.unit_enabled.is_none()
                || service.manual_process == Some(true)
                || (service.unit_active == Some(false) && !service.listeners.is_empty()))
        {
            return Err("Could not confirm the OpenRC xrdp process and service state. Review active sessions before removing the package.");
        }
        if protocol == DesktopProtocol::Rdp
            && report.init_system != Some(InitSystem::Systemd)
            && report.init_system != Some(InitSystem::OpenRc)
            && (!service.listeners.is_empty()
                || service.manual_process == Some(true)
                || !(service.unit_present == Some(false)
                    || (service.unit_active == Some(false)
                        && service.unit_enabled == Some(false))))
        {
            return Err("Stop xrdp and disable its service before removing the package. Then rescan.");
        }
    }

    let command = match (report.package_manager.as_deref(), intent) {
        (Some("dnf"), Intent::InstallAndStart) => "sudo dnf -y install",
        (Some("yum"), Intent::InstallAndStart) => "sudo yum -y install",
        (Some("zypper"), Intent::InstallAndStart) => "sudo zypper --non-interactive install",
        (Some("dnf" | "yum" | "zypper"), Intent::Uninstall) => "sudo rpm -e",
        (Some("pacman"), Intent::InstallAndStart) => "sudo pacman -S --needed --noconfirm",
        (Some("pacman"), Intent::Uninstall) => "sudo pacman -R --noconfirm",
        (Some("apk"), Intent::InstallAndStart) => "sudo apk add",
        (Some("apk"), Intent::Uninstall) => "sudo apk --no-network del",
        _ => return Err("Use the manual steps for this package action."),
    };
    let (id, title, effect) = match intent {
        Intent::InstallAndStart => ("install", "Install server package", "Installs the server from the configured repositories. Configure and start the service after installation."),
        Intent::Uninstall => ("uninstall", "Remove server package", "Removes the selected package without an explicit orphan cleanup or purge."),
        _ => return Err("Use the manual steps for this package action."),
    };
    let mut steps = Vec::new();
    if command == "sudo rpm -e" {
        // RPM checks dependents without asking a solver to remove them.
        steps.push(ActionStep {
            id: "rpm-removal-check",
            title: "Check single-package removal",
            command: format!("sudo rpm -e --test {package}").into(),
            effect: "Checks whether RPM can remove just the selected package before stopping services.",
            needs_root: true,
            undo_note: "The test transaction does not remove packages.",
        });
    }
    if intent == Intent::Uninstall
        && protocol == DesktopProtocol::Rdp
        && report.init_system == Some(InitSystem::Systemd)
    {
        steps.extend(xrdp_systemd_uninstall_steps(report)?);
    }
    if intent == Intent::Uninstall
        && protocol == DesktopProtocol::Rdp
        && report.init_system == Some(InitSystem::OpenRc)
        && service.unit_present == Some(true)
    {
        if service.unit_active == Some(true) {
            steps.push(ActionStep {
                id: "stop",
                title: "Stop xrdp",
                command: Cow::Borrowed("sudo rc-service xrdp stop"),
                effect: "Stops xrdp and may disconnect active sessions.",
                needs_root: true,
                undo_note: "Start xrdp again if needed.",
            });
        }
        if service.unit_enabled == Some(true) {
            steps.push(ActionStep {
                id: "disable",
                title: "Disable xrdp at boot",
                command: Cow::Borrowed("sudo rc-update del xrdp"),
                effect: "Removes xrdp from OpenRC runlevels before removing the package.",
                needs_root: true,
                undo_note: "Add xrdp to its prior OpenRC runlevel if needed.",
            });
        }
    }
    let packages = if protocol == DesktopProtocol::Vnc && intent == Intent::InstallAndStart
        && matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
    {
        super::registry::rpm_vnc_install_package(report)
            .ok_or("The selected TigerVNC package is not confirmed in the cache-only repository scan. Refresh package metadata and scan again.")?
            .to_owned()
    } else if protocol == DesktopProtocol::Rdp
        && intent == Intent::InstallAndStart
        && super::registry::rpm_rdp_packages(report).is_some()
    {
        super::registry::rpm_rdp_install_packages(report).ok_or(
            "A cache-only repository scan could not confirm the required XRDP packages. Refresh the package metadata and scan again.",
        )?
    } else {
        package.to_owned()
    };
    let packages = if protocol == DesktopProtocol::Vnc && intent == Intent::InstallAndStart {
        let audio = if report.package_manager.as_deref() == Some("pacman") { "libpulse" } else { "pulseaudio-utils" };
        format!("{packages} {audio} xclip")
    } else { packages };
    steps.push(ActionStep {
        id,
        title,
        command: Cow::Owned(format!("{command} {packages}")),
        effect,
        needs_root: true,
        undo_note: "Package changes are not reversed by service-state undo.",
    });
    let mut warnings = uninstall_warnings(report, protocol);
    if command == "sudo rpm -e" {
        warnings.push(format!("Confirm removal of {package}, which may have been installed outside Server Launcher. RPM will reject removal if another installed package requires it."));
    }
    if command == "sudo apk --no-network del" {
        warnings.push("Experimental. APK may remove dependencies with the selected package. A simulation must confirm every proposed purge is recorded for this component and is not shared with another component; otherwise nothing will be removed.".into());
    }
    Ok(ActionPlan {
        summary: title,
        steps,
        warnings,
    })
}

fn openrc_xrdp_plan(
    report: &ServiceInventoryReport,
    intent: Intent,
) -> Result<ActionPlan, &'static str> {
    if report.os_id.as_deref() != Some("alpine")
        || report.rdp.installed != Some(true)
        || report.rdp.unit_present != Some(true)
    {
        return Err("OpenRC actions require a detected Alpine xrdp service.");
    }
    let (id, title, command, effect) = match intent {
        Intent::Start => ("start", "Start xrdp", "sudo rc-service xrdp start", "Starts the xrdp service."),
        Intent::Stop => ("stop", "Stop xrdp", "sudo rc-service xrdp stop", "Stops xrdp and may disconnect active sessions."),
        Intent::Restart => ("restart", "Restart xrdp", "sudo rc-service xrdp restart", "Restarts xrdp and may disconnect active sessions."),
        _ => return Err("Use the manual steps for this OpenRC action."),
    };
    Ok(ActionPlan {
        summary: title,
        steps: vec![ActionStep {
            id,
            title,
            command: Cow::Borrowed(command),
            effect,
            needs_root: true,
            undo_note: "Use the reviewed Start or Stop action to change the xrdp state again.",
        }],
        warnings: vec![],
    })
}

fn uninstall_warnings(report: &ServiceInventoryReport, protocol: DesktopProtocol) -> Vec<String> {
    let service = report.service(protocol);
    let mut warnings = vec!["Uninstalling may disconnect remote sessions. Review the reported displays, process IDs, and owners before continuing.".into()];
    if !service.listeners.is_empty() || !service.displays.is_empty() {
        warnings.push("The following sessions or listeners may be disconnected:".into());
        for display in &service.displays {
            warnings.push(format!(
                "Display {} on port {} (owner: {}).",
                display.display,
                display.port,
                display.user.as_deref().unwrap_or("unknown")
            ));
        }
        for listener in &service.listeners {
            warnings.push(format!(
                "{} on {}:{} (PID: {}, owner: {}).",
                listener.process.as_deref().unwrap_or("Unknown process"),
                listener.address,
                listener.port,
                listener.pid.map_or_else(|| "unknown".into(), |pid| pid.to_string()),
                listener.owner.as_deref().unwrap_or("unknown")
            ));
        }
    }
    warnings
}

pub(crate) fn build_restore_plan(
    report: &ServiceInventoryReport,
    prior_active: Option<bool>,
    prior_enabled: Option<bool>,
    current_active: Option<bool>,
    current_enabled: Option<bool>,
    configured_loopback: Option<bool>,
) -> Result<ActionPlan, &'static str> {
    if super::registry::resolve(report) != super::registry::Release::Listed
        || super::registry::protocol_manual_only(report, DesktopProtocol::Rdp)
    {
        return Err("This OS release is unsupported for automated actions. See the manual instructions.");
    }
    let (Some(prior_active), Some(prior_enabled), Some(current_active), Some(current_enabled)) =
        (prior_active, prior_enabled, current_active, current_enabled)
    else {
        return Err("The previous or current xrdp service state is unknown; Undo is unavailable.");
    };

    if ((prior_active && !current_active) || (prior_enabled && !current_enabled))
        && configured_loopback != Some(true)
    {
        return Err("Confirm a loopback-only xrdp configuration before restoring running or boot-enabled state.");
    }
    let mut steps = Vec::new();
    if current_active != prior_active {
        let (id, title, command) = if prior_active {
            ("restore-start", "Restore running state", "sudo systemctl start xrdp.service")
        } else {
            ("restore-stop", "Restore stopped state", "sudo systemctl stop xrdp.service")
        };
        steps.push(restore_step(id, title, command));
    }
    if current_enabled != prior_enabled {
        let (id, title, command) = if prior_enabled {
            ("restore-enable", "Restore enabled-at-boot state", "sudo systemctl enable xrdp.service")
        } else {
            ("restore-disable", "Restore disabled-at-boot state", "sudo systemctl disable xrdp.service")
        };
        steps.push(restore_step(id, title, command));
    }
    if steps.is_empty() {
        return Err("xrdp already matches the state recorded before the last action.");
    }
    Ok(ActionPlan {
        summary: "Restore the xrdp state observed before the last action",
        steps,
        warnings: Vec::new(),
    })
}

fn restore_step(id: &'static str, title: &'static str, command: &'static str) -> ActionStep {
    ActionStep {
        id,
        title,
        command: Cow::Borrowed(command),
        effect: "Restores the prior active/enabled service state; package changes are not reversed.",
        needs_root: true,
        undo_note: "Restores the observed state from before the app action.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verified_ubuntu() -> ServiceInventoryReport {
        ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            os_version: Some("24.04".into()),
            init_system: Some(InitSystem::Systemd),
            package_manager: Some("apt".into()),
            package_scan_complete: Some(true),
            rdp: super::super::model::ServiceInventory {
                installed: Some(true),
                listener_scan_complete: true,
                configured_loopback: Some(true),
                manual_process: Some(false),
                unit_present: Some(true),
                unit_active: Some(false),
                unit_enabled: Some(false),
                ..Default::default()
            },
            xrdp_sesman_unit_present: Some(true),
            xrdp_sesman_unit_active: Some(false),
            xrdp_sesman_unit_enabled: Some(false),
            ..Default::default()
        }
    }

    #[test]
    fn xclip_can_be_added_to_an_existing_vnc_install() {
        let mut report = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            os_version: Some("24.04".into()),
            package_manager: Some("apt".into()),
            package_scan_complete: Some(true),
            ..Default::default()
        };
        report.vnc.installed = Some(true);
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallVncClipboard).unwrap();
        assert_eq!(plan.steps[0].command, "sudo apt-get --no-remove install -y xclip");
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallVncClipboard).is_err());
        report.package_scan_complete = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::InstallVncClipboard).is_err());
    }

    #[test]
    fn xrdp_key_access_requires_the_known_default_key_and_missing_membership() {
        let mut report = verified_ubuntu();
        let (protocol, intent) = (DesktopProtocol::Rdp, Intent::GrantXrdpKeyAccess);
        assert!(build_plan(&report, protocol, intent).is_err());
        report.xrdp_ssl_cert_member = Some(false);
        assert_eq!(build_plan(&report, protocol, intent).unwrap().steps[0].command, "sudo adduser xrdp ssl-cert");
        report.xrdp_ssl_cert_member = Some(true);
        assert!(build_plan(&report, protocol, intent).is_err());
    }

    #[test]
    fn kali_rdp_session_requires_a_regular_user_without_an_existing_file() {
        let mut report = verified_ubuntu();
        report.os_id = Some("kali".into());
        report.os_version = None;
        report.uid = Some(1000);
        report.rdp_session_file = Some(false);
        report.desktop_sessions.push("xfce".into());
        let action = Intent::ConfigureSession;
        let protocol = DesktopProtocol::Rdp;
        let plan = build_plan(&report, protocol, action).unwrap();
        assert_eq!(plan.steps[0].command, "setup-rdp-xsession");
        assert!(!plan.steps[0].needs_root);
        report.rdp_session_file = Some(true);
        assert!(build_plan(&report, protocol, action).is_err());
        report.rdp_session_file = Some(false);
        report.uid = Some(0);
        assert!(build_plan(&report, protocol, action).is_err());
    }

    #[test]
    fn debian_releases_offer_guarded_xfce_and_rdp_session_plans() {
        for version in ["12", "13"] {
            let mut report = verified_ubuntu();
            report.os_id = Some("debian".into());
            report.os_version = Some(version.into());
            report.uid = Some(1000);
            report.rdp_session_file = Some(false);
            report.desktop_sessions.clear();

            let desktop =
                build_plan(&report, DesktopProtocol::Rdp, Intent::InstallDesktop).unwrap();
            assert!(desktop.steps[0].command.ends_with("install -y xfce4 dbus-x11"));

            report.desktop_sessions.push("xfce".into());
            let session =
                build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).unwrap();
            assert_eq!(session.steps[0].command, "setup-rdp-xsession debian");
            report.rdp_session_file = Some(true);
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
        }

        let mut unlisted = verified_ubuntu();
        unlisted.os_id = Some("debian".into());
        unlisted.os_version = Some("11".into());
        assert!(
            build_plan(&unlisted, DesktopProtocol::Rdp, Intent::InstallDesktop).is_err()
        );
        assert!(build_plan(&unlisted, DesktopProtocol::Rdp, Intent::Stop).is_err());
    }

    #[test]
    fn rpm_rdp_session_uses_xclients_only_for_listed_release_and_empty_home() {
        for (id, version, manager, pretty_name) in [
            ("fedora", "45", "dnf", "Fedora 45"),
            ("almalinux", "9.6", "dnf", "AlmaLinux 9.6"),
            ("rocky", "8.10", "yum", "Rocky Linux 8.10"),
            ("centos", "9", "dnf", "CentOS Stream 9"),
            ("ol", "8.10", "dnf", "Oracle Linux Server 8.10"),
        ] {
            let mut report = verified_ubuntu();
            report.os_id = Some(id.into());
            report.os_version = Some(version.into());
            report.package_manager = Some(manager.into());
            report.os_pretty_name = Some(pretty_name.into());
            report.uid = Some(1000);
            report.rdp_session_file = Some(false);
            report.desktop_sessions.push("xfce".into());

            let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).unwrap();
            assert_eq!(plan.steps[0].command, "setup-rdp-xsession el", "{id} {version}");
            assert!(plan.steps[0].title.contains(".Xclients"));

            report.rdp_session_file = Some(true);
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
        }

        let mut unsupported = verified_ubuntu();
        unsupported.os_id = Some("rocky".into());
        unsupported.os_version = Some("10".into());
        unsupported.package_manager = Some("dnf".into());
        unsupported.uid = Some(1000);
        unsupported.rdp_session_file = Some(false);
        unsupported.desktop_sessions.push("xfce".into());
        assert!(build_plan(&unsupported, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
    }

    #[test]
    fn suse_rdp_session_uses_the_checked_xsession_path_only_for_listed_releases() {
        for (id, version) in [("opensuse-leap", "16.1"), ("opensuse-tumbleweed", "2026") ] {
            let mut report = verified_ubuntu();
            report.os_id = Some(id.into());
            report.os_version = Some(version.into());
            report.package_manager = Some("zypper".into());
            report.uid = Some(1000);
            report.rdp_session_file = Some(false);
            report.desktop_sessions.push("xfce".into());

            let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).unwrap();
            assert_eq!(plan.steps[0].command, "setup-rdp-xsession suse", "{id} {version}");
            assert!(plan.steps[0].title.contains(".xsession"));

            report.rdp_session_file = Some(true);
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
        }

        let mut unsupported = verified_ubuntu();
        unsupported.os_id = Some("opensuse-leap".into());
        unsupported.os_version = Some("15.6".into());
        unsupported.package_manager = Some("zypper".into());
        unsupported.uid = Some(1000);
        unsupported.rdp_session_file = Some(false);
        unsupported.desktop_sessions.push("xfce".into());
        assert!(build_plan(&unsupported, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
    }

    #[test]
    fn alpine_rdp_session_is_listed_openrc_only_and_requires_an_empty_regular_user_home() {
        let mut report = verified_ubuntu();
        report.os_id = Some("alpine".into());
        report.os_version = Some("3.24.4".into());
        report.package_manager = Some("apk".into());
        report.init_system = Some(InitSystem::OpenRc);
        report.uid = Some(1000);
        report.rdp_session_file = Some(false);
        report.desktop_sessions.push("xfce".into());

        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).unwrap();
        assert_eq!(plan.steps[0].command, "setup-rdp-xsession alpine");
        assert!(plan.warnings[0].contains("Experimental"));
        assert!(
            super::super::exec::command_for_step(&plan.steps[0], false, false)
                .unwrap()
                .contains("setup-rdp-xsession alpine")
        );

        report.rdp_session_file = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
        report.rdp_session_file = Some(false);
        report.uid = Some(0);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
        report.uid = Some(1000);
        report.os_version = Some("3.23.8".into());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
        report.os_version = Some("3.24.4".into());
        report.init_system = Some(InitSystem::Systemd);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::ConfigureSession).is_err());
    }

    #[test]
    fn opensuse_vnc_package_is_automated_but_unsupported_protocols_remain_manual() {
        let mut report = verified_ubuntu();
        report.os_id = Some("opensuse-leap".into());
        report.os_version = Some("16.0".into());
        report.package_manager = Some("zypper".into());
        report.vnc.installed = Some(false);
        let install = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallAndStart).unwrap();
        assert_eq!(install.steps.len(), 2);
        assert!(install.steps[0].command.contains("--dry-run"));
        assert!(install.steps[1].command.ends_with("xorg-x11-Xvnc"));
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Start)
            .unwrap_err()
            .contains("manual"));

        report.os_id = Some("arch".into());
        report.os_version = None;
        report.package_manager = Some("pacman".into());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart)
            .unwrap_err()
            .contains("manual only"));
    }

    #[test]
    fn fedora_desktop_uses_only_discovered_xfce_groups() {
        let mut report = verified_ubuntu();
        report.os_id = Some("fedora".into());
        report.os_version = Some("45".into());
        report.package_manager = Some("dnf".into());
        for group in ["xfce-desktop-environment", "xfce-desktop"] {
            report.dnf_xfce_group = Some(group.into());
            let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).unwrap();
            assert_eq!(plan.steps[0].command, format!("sudo dnf5 -y group install {group}"));
        }
        for group in [None, Some("other-desktop"), Some("xfce-desktop; id")] {
            report.dnf_xfce_group = group.map(str::to_owned);
            assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).is_err());
        }
    }

    #[test]
    fn epel_install_requires_confirmed_absence_and_enabled_builder_repository() {
        let mut report = verified_ubuntu();
        report.os_id = Some("rocky".into());
        report.os_version = Some("9.6".into());
        report.package_manager = Some("dnf".into());
        report.enabled_extra_repositories = Some("crb".into());
        let intent = Intent::InstallEpelRelease;
        assert!(build_plan(&report, DesktopProtocol::Rdp, intent).is_err());
        report.epel_release_installed = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Rdp, intent).unwrap().steps[0].command.contains("--repo=extras"));
        report.enabled_extra_repositories = Some("crb, epel".into());
        assert!(build_plan(&report, DesktopProtocol::Rdp, intent).is_err());
    }

    #[test]
    fn oracle_epel_plan_installs_then_enables_the_release_specific_repo() {
        let mut report = verified_ubuntu();
        report.os_id = Some("ol".into());
        report.os_version = Some("9.6".into());
        report.package_manager = Some("dnf".into());
        report.enabled_extra_repositories = Some("ol9_codeready_builder".into());
        report.epel_release_installed = Some(false);
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallEpelRelease).unwrap();
        assert!(plan.steps[0].command.contains("--repo=ol9_baseos_latest"));
        assert!(plan.steps[0].command.ends_with(" install oracle-epel-release-el9"));
        assert_eq!(plan.steps[1].command, "sudo dnf config-manager --enable ol9_developer_EPEL");
    }

    #[test]
    fn centos_epel_install_uses_signed_extras_common_packages() {
        let mut report = verified_ubuntu();
        report.os_id = Some("centos".into());
        report.os_version = Some("9".into());
        report.os_pretty_name = Some("CentOS Stream 9".into());
        report.package_manager = Some("dnf".into());
        report.enabled_extra_repositories = Some("crb".into());
        report.epel_release_installed = Some(false);
        let intent = Intent::InstallEpelRelease;
        assert!(build_plan(&report, DesktopProtocol::Rdp, intent).is_err());
        report.epel_next_release_installed = Some(false);
        let plan = build_plan(&report, DesktopProtocol::Rdp, intent).unwrap();
        assert_eq!(plan.steps[0].command, "sudo dnf -y --repo=extras-common --setopt=extras-common.gpgcheck=1 install epel-release epel-next-release");
    }

    #[test]
    fn builder_repository_plan_requires_the_release_specific_disabled_repo() {
        let mut report = verified_ubuntu();
        report.package_manager = Some("dnf".into());
        for (id, version, repo, flag) in [
            ("almalinux", "8.10", "powertools", "--set-enabled"),
            ("almalinux", "9.6", "crb", "--set-enabled"),
            ("rocky", "8.10", "powertools", "--set-enabled"),
            ("rocky", "9.6", "crb", "--set-enabled"),
            ("centos", "9", "crb", "--set-enabled"),
            ("ol", "8.10", "ol8_codeready_builder", "--enable"),
            ("ol", "9.6", "ol9_codeready_builder", "--enable"),
        ] {
            report.os_id = Some(id.into());
            report.os_pretty_name = (id == "centos").then(|| "CentOS Stream 9".into());
            report.os_version = Some(version.into());
            report.disabled_builder_repo = Some(repo.into());
            let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::EnableBuilderRepository).unwrap();
            assert_eq!(plan.steps[0].command, format!("sudo dnf config-manager {flag} {repo}"));
            if id == "centos" {
                report.os_pretty_name = Some("CentOS Linux 9".into());
                assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::EnableBuilderRepository).is_err());
                report.os_pretty_name = Some("CentOS Stream 9".into());
            }
            report.disabled_builder_repo = Some("epel".into());
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::EnableBuilderRepository).is_err());
        }
    }

    #[test]
    fn enterprise_desktop_requires_a_listed_release_and_discovered_group() {
        let mut report = verified_ubuntu();
        report.os_id = Some("rocky".into());
        report.os_version = Some("9.6".into());
        report.package_manager = Some("dnf".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).is_err());
        report.dnf_xfce_group = Some("xfce-desktop".into());
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).unwrap();
        assert_eq!(plan.steps[0].command, "sudo dnf -y group install xfce-desktop");
        report.os_version = Some("10".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).is_err());
    }

    #[test]
    fn suse_desktop_plan_checks_the_reviewed_release_and_pattern() {
        let mut report = verified_ubuntu();
        report.os_id = Some("opensuse-leap".into());
        report.os_version = Some("16.0".into());
        report.package_manager = Some("zypper".into());
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).unwrap();
        assert!(plan.steps[0].command.ends_with("--type pattern --dry-run xfce"));
        assert!(plan.steps[1].command.ends_with("--type pattern xfce"));
        assert!(plan.steps.iter().all(|step| super::super::exec::command_for_step(step, false, false).is_ok()));
        report.os_version = Some("16.1".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).is_err());
        report.os_id = Some("opensuse-tumbleweed".into());
        report.os_version = None;
        let rolling_plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).unwrap();
        assert_eq!(rolling_plan, plan);
    }

    #[test]
    fn arch_desktop_plan_uses_extra_without_refreshing_the_package_database() {
        let mut report = verified_ubuntu();
        report.os_id = Some("arch".into());
        report.os_version = None;
        report.package_manager = Some("pacman".into());
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).unwrap();
        assert_eq!(plan.steps[0].command, "sudo pacman -S --needed --noconfirm extra/xfce4");
        assert!(super::super::exec::command_for_step(&plan.steps[0], false, false).is_ok());
        report.os_id = Some("archarm".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).is_err());
    }

    #[test]
    fn alpine_desktop_plan_uses_only_pinned_repositories() {
        let mut report = verified_ubuntu();
        report.os_id = Some("alpine".into());
        report.os_version = Some("3.24.4".into());
        report.package_manager = Some("apk".into());
        report.init_system = Some(InitSystem::OpenRc);
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).unwrap();
        assert!(plan.steps[0].command.ends_with("--simulate add xfce4 dbus-x11"));
        assert!(plan.steps[1].command.contains("/v3.24/community"));
        assert!(plan.steps.iter().all(|step| super::super::exec::command_for_step(step, false, false).is_ok()));
        report.os_version = Some("3.23".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).is_err());
    }

    #[test]
    fn alpine_vnc_removal_is_gated_by_the_apk_transaction_preview() {
        let mut report = verified_ubuntu();
        report.os_id = Some("alpine".into());
        report.os_version = Some("3.24.4".into());
        report.package_manager = Some("apk".into());
        report.init_system = Some(InitSystem::OpenRc);
        report.vnc.installed = Some(true);
        report.vnc.unit_present = Some(true);
        report.vnc.unit_active = Some(false);
        report.vnc.unit_enabled = Some(false);
        report.vnc.manual_process = Some(false);
        report.vnc.listener_scan_complete = true;
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::Uninstall).unwrap();
        assert_eq!(plan.steps[0].command, "sudo apk --no-network del tigervnc");
        assert!(plan.warnings[0].contains("simulation"));
        assert!(super::super::exec::command_for_step(&plan.steps[0], false, false).is_ok());
    }

    #[test]
    fn kali_uses_reviewed_apt_packages_and_rdp_loopback_gate() {
        let mut report = verified_ubuntu();
        report.os_id = Some("kali".into());
        report.os_version = None;
        report.vnc.installed = Some(false);
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallAndStart).unwrap();
        assert!(plan.steps[1].command.ends_with("tigervnc-standalone-server tigervnc-tools dbus-x11 pulseaudio-utils xclip"));
        report.rdp.configured_loopback = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());
        report.rdp.configured_loopback = Some(true);
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).unwrap();
        assert!(plan.steps[1].command.ends_with("xrdp xorgxrdp dbus-x11"));
    }

    #[test]
    fn session_removal_is_available_only_for_a_recorded_app_owned_template() {
        let mut report = verified_ubuntu();
        report.uid = Some(1000);
        report.rdp_session_owned = Some("debian".into());
        let rdp = build_plan(&report, DesktopProtocol::Rdp, Intent::RemoveSession).unwrap();
        assert_eq!(rdp.steps[0].command, "remove-rdp-xsession debian");
        report.rdp_session_owned = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::RemoveSession).is_err());

        report.vnc_session_owned = Some("legacy".into());
        let vnc = build_plan(&report, DesktopProtocol::Vnc, Intent::RemoveSession).unwrap();
        assert_eq!(vnc.steps[0].command, "remove-vnc-xstartup legacy");
        report.vnc_session_owned = None;
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::RemoveSession).is_err());
    }

    #[test]
    fn desktop_install_preserves_existing_xfce_and_disallows_package_removal() {
        let mut report = verified_ubuntu();
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallDesktop).unwrap();
        assert!(plan.steps[0].command.ends_with("--no-remove install -y xfce4 dbus-x11"));
        report.os_id = Some("kali".into());
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::InstallDesktop).unwrap();
        assert!(plan.steps[0].command.ends_with("kali-desktop-xfce dbus-x11"));
        report.desktop_sessions.push("xfce".into());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallDesktop).is_err());
    }

    #[test]
    fn leftover_xfce_settings_have_a_separate_review() {
        let mut report = verified_ubuntu();
        report.uid = Some(1000);
        report.package_scan_complete = Some(true);
        report.desktop_sessions.clear();
        report.xfce_settings_present = Some(true);
        report.xfce_core_executables = None;
        assert!(build_desktop_removal_plan(&report, &[], true).is_err());
        report.xfce_core_executables = Some("xfwm4".into());
        assert!(build_desktop_removal_plan(&report, &[], true).is_err());
        report.xfce_core_executables = Some(String::new());
        let plan = build_desktop_removal_plan(&report, &[], true).unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(plan.steps[0].id, "delete-xfce-data");
        assert!(!plan.steps[0].needs_root);
        assert!(build_desktop_removal_plan(&report, &[], false).is_err());
        report.desktop_sessions.push("xfce".into());
        assert!(build_desktop_removal_plan(&report, &[], true).is_err());
    }

    #[test]
    fn desktop_removal_requires_the_installed_apt_package_and_quiet_services() {
        let mut report = verified_ubuntu();
        report.package_scan_complete = Some(true);
        report.installed_packages = vec![super::super::model::InstalledPackage {
            name: "xfce4".into(),
            version: "4.18.1".into(),
        }];
        report.rdp.listener_scan_complete = true;
        report.rdp.manual_process = Some(false);
        report.rdp.unit_active = Some(false);
        report.vnc.listener_scan_complete = true;
        report.vnc.manual_process = Some(false);
        report.vnc.unit_active = Some(false);

        let plan = build_desktop_removal_plan(&report, &["xfce4".into()], false).unwrap();
        assert!(plan.steps[1].command.contains("remove -y xfce4"));
        assert!(plan.steps[1].command.contains("AutomaticRemove=false"));
        assert!(build_desktop_removal_plan(&report, &["dbus-x11".into()], false).is_err());

        report.vnc.unit_present = Some(false);
        report.vnc.unit_active = None;
        assert!(build_desktop_removal_plan(&report, &["xfce4".into()], false).is_ok());

        report.vnc.unit_active = Some(true);
        assert!(build_desktop_removal_plan(&report, &["xfce4".into()], false).is_err());
        report.vnc.unit_active = Some(false);
        report.xrdp_sesman_unit_active = Some(true);
        assert!(build_desktop_removal_plan(&report, &["xfce4".into()], false).is_err());
    }

    #[test]
    fn apt_vnc_startup_plan_uses_release_specific_paths() {
        let mut report = verified_ubuntu();
        report.uid = Some(1000);
        report.vnc.installed = Some(true);
        report.vnc_session_file = Some(false);
        report.vnc_display_one_mapping = Some(super::super::model::VncDisplayMapping::SshUser);
        report.desktop_sessions.push("xfce".into());
        for (id, version, mode) in [
            ("debian", "12", "legacy"),
            ("debian", "13", "xdg"),
            ("ubuntu", "22.04", "legacy"),
            ("ubuntu", "24.04", "legacy"),
            ("ubuntu", "26.04", "xdg"),
        ] {
            report.os_id = Some(id.into());
            report.os_version = Some(version.into());
            let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).unwrap();
            assert_eq!(plan.steps.len(), 1);
            assert!(plan.steps[0].command.ends_with(mode));
            assert!(!plan.steps[0].needs_root);
            let reviewed = super::super::exec::command_for_step(&plan.steps[0], false, false).unwrap();
            assert!(reviewed.contains("$localhost = \"yes\";"));
        }
        report.os_id = Some("kali".into());
        report.os_version = None;
        report.vnc.version = Some("1.16.2+dfsg-1".into());
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).unwrap();
        assert_eq!(plan.steps[0].command, "setup-vnc-xstartup xdg");
        report.vnc.version = Some("1.15.0+dfsg-2.2".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).is_err());
        report.vnc.version = Some("1.16.2+dfsg-1".into());
        report.vnc_session_file = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).is_err());
        report.vnc_session_file = Some(false);
        report.uid = Some(999);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).is_err());
    }

    #[test]
    fn apt_vnc_setup_assigns_a_free_display_mapping() {
        let mut report = verified_ubuntu();
        report.uid = Some(1000);
        report.vnc.installed = Some(true);
        report.vnc_session_file = Some(false);
        report.vnc_display_one_mapping = Some(super::super::model::VncDisplayMapping::Missing);
        report.vnc_display_one_template_available = Some(true);
        report.desktop_sessions.push("xfce".into());

        let mut existing = report.clone();
        existing.vnc_display_one_mapping = Some(super::super::model::VncDisplayMapping::Unassigned);
        let existing_plan = build_plan(&existing, DesktopProtocol::Vnc, Intent::ConfigureSession)
            .unwrap();
        assert_eq!(existing_plan.steps[0].id, "vnc-display-one-mapping");

        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[0].command, "setup-vnc-display-one-mapping");
        assert_eq!(plan.steps[1].id, "vnc-xstartup");
        assert!(plan.steps[0].needs_root);
        assert!(super::super::exec::command_for_step(&plan.steps[0], false, false)
            .unwrap()
            .starts_with("sudo -n -- sh -c "));
        assert!(super::super::exec::command_for_step(&plan.steps[0], false, true)
            .unwrap()
            .starts_with("sudo -k -S -p '' -- sh -c "));
        assert!(super::super::exec::command_for_step(&plan.steps[0], true, false).is_err());

        report.vnc_display_one_template_available = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).is_err());
        report.vnc_display_one_mapping = Some(super::super::model::VncDisplayMapping::OtherUser);
        report.vnc_display_one_template_available = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).is_err());

        report.os_id = Some("fedora".into());
        report.os_version = Some("45".into());
        report.package_manager = Some("dnf".into());
        report.init_system = Some(InitSystem::Systemd);
        report.vnc_display_one_mapping = Some(super::super::model::VncDisplayMapping::Missing);
        let fedora_plan = build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).unwrap();
        assert_eq!(fedora_plan.steps[0].id, "vnc-display-one-mapping");
        assert_eq!(fedora_plan.steps[1].command, "setup-vnc-xstartup fedora");

        report.os_id = Some("rocky".into());
        report.os_version = Some("9.6".into());
        report.vnc.version = Some("1.14.1-2.el9".into());
        let rocky_plan = build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).unwrap();
        assert_eq!(rocky_plan.steps[0].command, "setup-vnc-display-one-mapping");
        assert_eq!(rocky_plan.steps[1].command, "setup-vnc-xstartup rpm-xdg");
        assert!(super::super::exec::command_for_step(&rocky_plan.steps[1], false, false)
            .unwrap()
            .contains("setup-vnc-xstartup rpm-xdg"));
    }

    #[test]
    fn alpine_vnc_session_uses_guarded_xdg_config_without_a_systemd_mapping() {
        use super::super::model::{VncLocalhostConfig, VncPasswordFileStatus};

        let mut report = verified_ubuntu();
        report.os_id = Some("alpine".into());
        report.os_version = Some("3.24.4".into());
        report.package_manager = Some("apk".into());
        report.init_system = Some(InitSystem::OpenRc);
        report.uid = Some(1000);
        report.desktop_sessions.push("xfce".into());
        report.vnc.version = Some("1.16.2-r0".into());
        report.vnc.installed = Some(true);
        report.vnc_session_file = Some(false);

        let configure =
            build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).unwrap();
        assert_eq!(configure.steps.len(), 1);
        assert_eq!(configure.steps[0].command, "setup-vnc-xstartup rpm-xdg");
        assert!(!configure.steps[0].needs_root);

        report.vnc_session_file = Some(true);
        report.vnc_managed_session_config = true;
        report.vnc_localhost_config = Some(VncLocalhostConfig::Unknown);
        report.vnc_password_file_status = Some(VncPasswordFileStatus::Missing);
        let password = build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).unwrap();
        assert_eq!(password.steps[0].command, "setup-vnc-password xdg");

        report.vnc.version = Some("1.15.0-r0".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).is_err());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword)
            .unwrap_err()
            .contains("Alpine 3.24"));
        report.vnc.version = Some("1.16.2-r0".into());
        report.os_version = Some("3.25.0".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).is_err());
    }

    #[test]
    fn arch_vnc_session_uses_detected_xdg_config_and_packaged_unit() {
        use super::super::model::{VncDisplayMapping, VncLocalhostConfig, VncPasswordFileStatus};

        let mut report = verified_ubuntu();
        report.os_id = Some("arch".into());
        report.os_version = None;
        report.package_manager = Some("pacman".into());
        report.init_system = Some(InitSystem::Systemd);
        report.vnc.version = Some("1.16.2-6".into());
        report.vnc.installed = Some(true);
        report.vnc.listener_scan_complete = true;
        report.vnc.manual_process = Some(false);
        report.vnc_session_file = Some(false);
        report.uid = Some(1000);
        report.desktop_sessions.push("xfce".into());
        report.vnc_display_one_mapping = Some(VncDisplayMapping::Missing);
        report.vnc_display_one_template_available = Some(true);
        report.vnc_display_one_unit_present = Some(true);
        report.vnc_display_one_unit_active = Some(false);

        let configure = build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).unwrap();
        assert_eq!(configure.steps[0].command, "setup-vnc-display-one-mapping");
        assert_eq!(configure.steps[1].command, "setup-vnc-xstartup rpm-xdg");
        assert!(configure.warnings[0].contains("Experimental"));

        report.vnc_session_file = Some(true);
        report.vnc_managed_session_config = true;
        report.vnc_localhost_config = Some(VncLocalhostConfig::Confirmed);
        report.vnc_password_file_status = Some(VncPasswordFileStatus::Missing);
        let password = build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).unwrap();
        assert_eq!(password.steps[0].command, "setup-vnc-password xdg");

        report.vnc_password_file_status = Some(VncPasswordFileStatus::Ready);
        report.vnc_display_one_mapping = Some(VncDisplayMapping::SshUser);
        let start = build_plan(&report, DesktopProtocol::Vnc, Intent::Start).unwrap();
        assert_eq!(start.steps[0].command, "sudo systemctl start vncserver@:1.service");

        report.vnc.version = Some("1.13.2-1".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::ConfigureSession).is_err());
    }

    #[test]
    fn vnc_password_plan_requires_a_missing_file_and_managed_session() {
        use super::super::model::{VncLocalhostConfig, VncPasswordFileStatus};

        let mut report = verified_ubuntu();
        report.uid = Some(1000);
        report.vnc.installed = Some(true);
        report.vnc_session_file = Some(true);
        report.vnc_localhost_config = Some(VncLocalhostConfig::Unknown);
        report.vnc_password_file_status = Some(VncPasswordFileStatus::Missing);
        for (id, version, mode) in [
            ("debian", "12", "legacy"),
            ("debian", "13", "xdg"),
            ("ubuntu", "22.04", "legacy"),
            ("ubuntu", "24.04", "legacy"),
            ("ubuntu", "26.04", "xdg"),
        ] {
            report.os_id = Some(id.into());
            report.os_version = Some(version.into());
            let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).unwrap();
            assert_eq!(plan.steps[0].command, format!("setup-vnc-password {mode}"));
            assert!(!plan.steps[0].needs_root);
            assert!(super::super::exec::command_for_step(&plan.steps[0], false, false)
                .unwrap().ends_with(&format!("setup-vnc-password {mode}")));
        }
        report.os_id = Some("fedora".into());
        report.os_version = Some("45".into());
        report.package_manager = Some("dnf".into());
        report.init_system = Some(InitSystem::Systemd);
        report.vnc_managed_session_config = true;
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).unwrap();
        assert_eq!(plan.steps[0].command, "setup-vnc-password xdg");
        report.os_id = Some("rocky".into());
        report.os_version = Some("9.6".into());
        report.package_manager = Some("dnf".into());
        report.vnc.version = Some("1.14.1-2.el9".into());
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).unwrap();
        assert_eq!(plan.steps[0].command, "setup-vnc-password xdg");
        report.vnc.version = Some("1.13.1-4.el9".into());
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).unwrap();
        assert_eq!(plan.steps[0].command, "setup-vnc-password legacy");
        report.vnc.version = Some("1.14.1-2.el9".into());
        report.os_id = Some("fedora".into());
        report.os_version = Some("45".into());
        report.package_manager = Some("dnf".into());
        report.vnc_managed_session_config = false;
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).is_err());
        report.vnc_managed_session_config = true;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::SetVncPassword).is_err());
        report.os_id = Some("ubuntu".into());
        report.os_version = Some("24.04".into());
        report.package_manager = Some("apt".into());
        report.vnc_password_file_status = Some(VncPasswordFileStatus::Ready);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).is_err());
        report.vnc_password_file_status = Some(VncPasswordFileStatus::Missing);
        report.uid = Some(999);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).is_err());
        report.uid = Some(0);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::SetVncPassword).is_err());
    }

    #[test]
    fn vnc_password_validation_matches_tigervnc_input_limits() {
        assert!(!valid_vnc_password(""));
        assert!(!valid_vnc_password("short"));
        assert!(valid_vnc_password("123456"));
        assert!(valid_vnc_password("12345678"));
        assert!(!valid_vnc_password("123456789"));
        assert!(!valid_vnc_password("abc\ndef"));
        assert!(!valid_vnc_password("éééééé"));
    }

    #[test]
    fn apt_vnc_lifecycle_requires_a_confirmed_private_display_one() {
        use super::super::model::{VncDisplayMapping, VncLocalhostConfig, VncPasswordFileStatus};

        let mut report = verified_ubuntu();
        report.uid = Some(1000);
        report.desktop_sessions.push("xfce".into());
        report.vnc.installed = Some(true);
        report.vnc.listener_scan_complete = true;
        report.vnc.manual_process = Some(false);
        report.vnc_session_file = Some(true);
        report.vnc_display_one_mapping = Some(VncDisplayMapping::SshUser);
        report.vnc_display_one_template_available = Some(true);
        report.vnc_display_one_unit_present = Some(true);
        report.vnc_display_one_unit_active = Some(false);
        report.vnc_password_file_status = Some(VncPasswordFileStatus::Ready);
        report.vnc_localhost_config = Some(VncLocalhostConfig::Confirmed);
        report.vnc_xstartup_legacy = true;

        let start = build_plan(&report, DesktopProtocol::Vnc, Intent::Start).unwrap();
        assert_eq!(
            start.steps[0].command,
            "sudo systemctl start tigervncserver@:1.service"
        );
        assert!(start.steps[0].needs_root);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).is_err());

        report.vnc_display_one_unit_active = Some(true);
        report.vnc.listeners.push(super::super::model::Listener {
            address: "127.0.0.1".into(),
            port: 5901,
            process: Some("Xtigervnc".into()),
            pid: Some(1234),
            owner: Some("ubuntu".into()),
        });
        for (intent, verb) in [(Intent::Stop, "stop"), (Intent::Restart, "restart")] {
            let plan = build_plan(&report, DesktopProtocol::Vnc, intent).unwrap();
            assert_eq!(
                plan.steps[0].command,
                format!("sudo systemctl {verb} tigervncserver@:1.service")
            );
        }

        report.vnc_localhost_config = Some(VncLocalhostConfig::NotConfirmed);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Restart).is_err());
        report.vnc_localhost_config = Some(VncLocalhostConfig::Confirmed);
        report.vnc_display_one_mapping = Some(VncDisplayMapping::OtherUser);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).is_err());
        report.vnc_display_one_mapping = Some(VncDisplayMapping::SshUser);
        report.uid = Some(999);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Start).is_err());
        report.uid = Some(1000);
        report.os_version = Some("24.10".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Start).is_err());
    }

    #[test]
    fn fedora_vnc_lifecycle_uses_its_discovered_service_and_requires_readiness() {
        use super::super::model::{VncDisplayMapping, VncLocalhostConfig, VncPasswordFileStatus};

        let mut report = verified_ubuntu();
        report.os_id = Some("fedora".into());
        report.os_version = Some("45".into());
        report.package_manager = Some("dnf".into());
        report.init_system = Some(InitSystem::Systemd);
        report.uid = Some(1000);
        report.desktop_sessions.push("xfce".into());
        report.vnc.installed = Some(true);
        report.vnc.listener_scan_complete = true;
        report.vnc.manual_process = Some(false);
        report.vnc_session_file = Some(true);
        report.vnc_managed_session_config = true;
        report.vnc_display_one_mapping = Some(VncDisplayMapping::SshUser);
        report.vnc_display_one_template_available = Some(true);
        report.vnc_display_one_unit_present = Some(true);
        report.vnc_display_one_unit_active = Some(false);
        report.vnc_password_file_status = Some(VncPasswordFileStatus::Ready);
        report.vnc_localhost_config = Some(VncLocalhostConfig::Confirmed);

        let start = build_plan(&report, DesktopProtocol::Vnc, Intent::Start).unwrap();
        assert_eq!(start.steps[0].command, "sudo systemctl start vncserver@:1.service");
        report.vnc_display_one_unit_active = Some(true);
        report.vnc.listeners.push(super::super::model::Listener {
            address: "127.0.0.1".into(),
            port: 5901,
            process: Some("Xtigervnc".into()),
            pid: Some(1234),
            owner: Some("fedora".into()),
        });
        let stop = build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).unwrap();
        assert_eq!(stop.steps[0].command, "sudo systemctl stop vncserver@:1.service");
        report.vnc_display_one_mapping = Some(VncDisplayMapping::OtherUser);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).is_err());
    }

    #[test]
    fn enterprise_linux_vnc_lifecycle_selects_versioned_config_and_requires_all_gates() {
        use super::super::model::{VncDisplayMapping, VncLocalhostConfig, VncPasswordFileStatus};

        let mut report = verified_ubuntu();
        report.os_id = Some("rocky".into());
        report.os_version = Some("9.6".into());
        report.package_manager = Some("dnf".into());
        report.init_system = Some(InitSystem::Systemd);
        report.uid = Some(1000);
        report.vnc.version = Some("1.14.1-2.el9".into());
        report.vnc.installed = Some(true);
        report.vnc.listener_scan_complete = true;
        report.vnc.manual_process = Some(false);
        report.vnc_session_file = Some(true);
        report.vnc_managed_session_config = true;
        report.vnc_display_one_mapping = Some(VncDisplayMapping::SshUser);
        report.vnc_display_one_template_available = Some(true);
        report.vnc_display_one_unit_present = Some(true);
        report.vnc_display_one_unit_active = Some(false);
        report.vnc_password_file_status = Some(VncPasswordFileStatus::Ready);
        report.vnc_localhost_config = Some(VncLocalhostConfig::Confirmed);
        report.desktop_sessions.push("xfce".into());

        let start = build_plan(&report, DesktopProtocol::Vnc, Intent::Start).unwrap();
        assert_eq!(start.steps[0].command, "sudo systemctl start vncserver@:1.service");
        report.vnc_display_one_unit_active = Some(true);
        report.vnc.listeners.push(super::super::model::Listener {
            address: "127.0.0.1".into(),
            port: 5901,
            process: Some("Xtigervnc".into()),
            pid: Some(1234),
            owner: Some("rocky".into()),
        });
        let stop = build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).unwrap();
        assert_eq!(stop.steps[0].command, "sudo systemctl stop vncserver@:1.service");

        report.vnc_managed_session_config = false;
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Restart).is_err());
        report.vnc_managed_session_config = true;
        report.vnc.version = Some("unknown".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).is_err());
    }

    #[test]
    fn linux_actions_require_a_listed_release() {
        let mut report = verified_ubuntu();
        for version in [None, Some("24.10")] {
            report.os_version = version.map(str::to_owned);
            for intent in [Intent::InstallAndStart, Intent::InstallAudio, Intent::Uninstall] {
                let error = build_plan(&report, DesktopProtocol::Rdp, intent).unwrap_err();
                assert!(error.contains("unsupported for automated actions"));
            }
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Stop).is_err());
        }
    }

    #[test]
    fn windows_service_actions_require_elevation_and_an_exact_vendor_service() {
        let mut report = verified_ubuntu();
        report.os_id = Some("windows".into());
        report.os_version = Some("20348".into());
        report.os_pretty_name = Some("Windows Server 2022 (ServerStandard)".into());
        report.rdp.connection_enabled = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
        report.windows_admin = Some(true);
        for intent in [Intent::Start, Intent::Restart] {
            assert!(build_plan(&report, DesktopProtocol::Rdp, intent)
                .unwrap_err().contains("tunnel-only access"));
        }
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::Stop).unwrap();
        assert!(!plan.steps[0].needs_root);
        assert!(super::super::exec::command_for_step(&plan.steps[0], false, false)
            .unwrap().starts_with("powershell.exe -NoProfile"));
        for verb in ["start", "restart"] {
            let mut step = plan.steps[0].clone();
            step.command = format!("windows-service {verb} TermService").into();
            assert!(super::super::exec::command_for_step(&step, false, false).is_err());
        }
        report.vnc.installed = Some(true);
        report.vnc.windows_service = Some("tvnserver-custom".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Start).is_err());
        report.vnc.windows_service = Some("tvnserver".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).is_ok());
        report.os_version = Some("99999".into());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Stop).is_err());
    }

    #[test]
    fn audio_install_requires_a_matching_repository_candidate() {
        let mut report = verified_ubuntu();
        report.uid = Some(1000);
        report.rdp_session_file = Some(true);
        report.audio_stack = Some("PipeWire".into());
        report.xrdp_audio_installed = Some(false);
        report.xrdp_audio_candidate = Some("pulseaudio-module-xrdp".into());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAudio).is_err());
        report.xrdp_audio_candidate = Some("pipewire-module-xrdp".into());
        report.rdp_session_file = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAudio).is_err());
        report.rdp_session_file = Some(true);
        report.audio_stack = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAudio).is_err());
        report.audio_stack = Some("PipeWire".into());
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAudio).unwrap();
        assert!(plan.steps[0].command.ends_with("install -y pipewire-module-xrdp"));
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::InstallAudio).is_err());
        report.xrdp_audio_installed = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAudio).is_err());
    }

    #[test]
    fn rpm_audio_actions_use_only_the_detected_stack_candidate() {
        let mut report = verified_ubuntu();
        report.os_id = Some("rocky".into());
        report.os_version = Some("9".into());
        report.package_manager = Some("dnf".into());
        report.uid = Some(1000);
        report.rdp_session_file = Some(true);
        report.audio_stack = Some("PulseAudio".into());
        report.xrdp_audio_installed = Some(false);
        report.xrdp_audio_candidate = Some("pulseaudio-module-xrdp".into());
        let install = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAudio).unwrap();
        assert_eq!(install.steps[0].command, "sudo dnf -y install pulseaudio-module-xrdp");

        report.xrdp_audio_installed = Some(true);
        report.xrdp_audio_package = Some("pulseaudio-module-xrdp".into());
        let remove = build_plan(&report, DesktopProtocol::Rdp, Intent::RemoveAudio).unwrap();
        assert_eq!(remove.steps[0].command, "sudo rpm -e --test pulseaudio-module-xrdp");
        assert_eq!(remove.steps[1].command, "sudo rpm -e pulseaudio-module-xrdp");
    }

    #[test]
    fn xrdp_uninstall_stops_and_disables_before_removing() {
        let mut report = verified_ubuntu();
        report.rdp.unit_active = Some(true);
        report.rdp.unit_enabled = Some(true);
        report.xrdp_sesman_unit_active = Some(true);
        report.xrdp_sesman_unit_enabled = Some(true);
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall).unwrap();
        assert_eq!(
            plan.steps.iter().map(|step| step.id).collect::<Vec<_>>(),
            [
                "stop-xrdp",
                "stop-sesman",
                "disable-xrdp",
                "disable-sesman",
                "uninstall"
            ]
        );
        assert_eq!(plan.steps[0].command, "sudo systemctl stop xrdp.service");
        assert_eq!(plan.steps[1].command, "sudo systemctl stop xrdp-sesman.service");
        assert!(plan.steps[4].command.ends_with("remove -y xrdp"));
        assert!(plan.steps[4].command.contains("DPkg::Lock::Timeout=60"));
    }

    #[test]
    fn apt_xrdp_reset_purges_only_xrdp_and_reviews_cleanup_separately() {
        let mut report = verified_ubuntu();
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::UninstallReset).unwrap();
        let [.., purge, cleanup] = plan.steps.as_slice() else {
            panic!("expected purge and cleanup steps");
        };
        assert_eq!(purge.id, "uninstall");
        assert!(purge.command.ends_with("purge -y xrdp"));
        assert_eq!(cleanup.command, "sudo setup-reset-xrdp");
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::UninstallReset).is_err());
        report.rdp.listener_scan_complete = false;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::UninstallReset).is_err());
    }

    #[test]
    fn xrdp_uninstall_skips_absent_sesman_and_rejects_unknown_sesman_state() {
        let mut report = verified_ubuntu();
        report.xrdp_sesman_unit_present = Some(false);
        report.xrdp_sesman_unit_active = Some(false);
        report.xrdp_sesman_unit_enabled = Some(false);
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall).unwrap();
        assert_eq!(
            plan.steps.iter().map(|step| step.id).collect::<Vec<_>>(),
            ["uninstall"]
        );

        report.xrdp_sesman_unit_present = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall).is_err());
    }

    #[test]
    fn xrdp_lifecycle_requires_loopback_before_starting() {
        let mut report = verified_ubuntu();
        for binding in [None, Some(false)] {
            report.rdp.configured_loopback = binding;
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Restart).is_err());
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Stop).is_ok());
        }
    }

    #[test]
    fn ubuntu_xrdp_service_actions_and_listener_fix_are_separate() {
        let mut report = verified_ubuntu();
        report.rdp.configured_loopback = Some(false);
        report.rdp.configured_port = Some(3389);
        report.xrdp_sesman_unit_present = Some(true);
        for (intent, action) in [(Intent::Start, "start"), (Intent::Restart, "restart")] {
            let plan = build_plan(&report, DesktopProtocol::Rdp, intent).unwrap();
            assert_eq!(plan.steps[0].command, format!("sudo systemctl {action} xrdp-sesman.service"));
            assert_eq!(plan.steps[1].id, action);
        }
        report.rdp.unit_active = Some(true);
        let fix = build_plan(&report, DesktopProtocol::Rdp, Intent::RestrictXrdp).unwrap();
        assert_eq!(fix.steps[0].command, "sudo setup-bind-existing-ubuntu-xrdp");
        assert_eq!(fix.steps[1].id, "restart");
    }

    #[test]
    fn xrdp_uninstall_requires_completed_listener_inventory() {
        let mut report = verified_ubuntu();
        report.rdp.listener_scan_complete = false;
        for (os, version, manager) in [("ubuntu", "24.04", "apt"), ("fedora", "45", "dnf")] {
            report.os_id = Some(os.into());
            report.os_version = Some(version.into());
            report.package_manager = Some(manager.into());
            assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall)
                .unwrap_err()
                .contains("listener scan did not complete"));
        }
    }

    #[test]
    fn xrdp_package_can_be_removed_when_its_systemd_units_are_missing() {
        let mut report = verified_ubuntu();
        report.rdp.unit_present = Some(false);
        report.xrdp_sesman_unit_present = Some(false);
        report.xrdp_sesman_unit_active = Some(false);
        report.xrdp_sesman_unit_enabled = Some(false);
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall).unwrap();
        assert_eq!(plan.steps.iter().map(|step| step.id).collect::<Vec<_>>(), ["uninstall"]);

        report.rdp.unit_present = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall).is_err());
    }

    #[test]
    fn vnc_uninstall_removes_only_the_stopped_server_package() {
        let mut report = verified_ubuntu();
        report.vnc.installed = Some(true);
        report.vnc.unit_present = Some(false);
        report.vnc.manual_process = Some(false);
        report.vnc.listener_scan_complete = true;
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::Uninstall).unwrap();
        assert_eq!(plan.steps.len(), 1);
        let command = super::super::exec::command_for_step(&plan.steps[0], false, false).unwrap();
        assert!(command.ends_with("'apt-get' '-o' 'DPkg::Lock::Timeout=60' '-o' 'APT::Get::AutomaticRemove=false' 'remove' '-y' 'tigervnc-standalone-server'"));
        report.vnc.manual_process = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Uninstall).is_err());
    }

    #[test]
    fn apt_vnc_uninstall_disables_only_the_confirmed_managed_display() {
        let mut report = verified_ubuntu();
        report.vnc.installed = Some(true);
        report.vnc.unit_present = Some(true);
        report.vnc.unit_active = Some(false);
        report.vnc.unit_enabled = Some(true);
        report.vnc.manual_process = Some(false);
        report.vnc.listener_scan_complete = true;
        report.vnc_display_one_mapping = Some(super::super::model::VncDisplayMapping::SshUser);
        report.vnc_display_one_unit_present = Some(true);
        report.vnc_display_one_unit_active = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Uninstall).is_err());

        report.vnc_only_enabled_apt_display_one = true;
        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::Uninstall).unwrap();
        assert_eq!(plan.steps[0].command, "sudo systemctl disable tigervncserver@:1.service");
        assert_eq!(plan.steps[1].id, "uninstall");
    }

    #[test]
    fn fresh_ubuntu_xrdp_installs_with_startup_guard_before_starting() {
        let mut report = verified_ubuntu();
        report.rdp.installed = Some(false);
        report.rdp.configured_loopback = None;
        report.rdp.unit_present = Some(false);
        report.rdp.listener_scan_complete = true;
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).unwrap();
        assert!(plan.steps[1].command.starts_with("sudo setup-fresh-ubuntu-xrdp "));
        let command = super::super::exec::command_for_step(&plan.steps[1], false, true).unwrap();
        assert!(command.starts_with("sudo -k -S -p '' -- sh -c "));
        assert_eq!(plan.steps[2].command, "sudo setup-bind-ubuntu-xrdp");
        assert_eq!(plan.steps[3].command, "sudo systemctl start xrdp.service");
        report.rdp.configured_loopback = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());
    }

    #[test]
    fn creates_fixed_reviewable_xrdp_steps() {
        let mut report = verified_ubuntu();
        report.rdp.installed = Some(false);
        let plan = build_plan(
            &report,
            DesktopProtocol::Rdp,
            Intent::InstallAndStart,
        )
        .unwrap();
        assert_eq!(plan.steps.len(), 4);
        assert_eq!(
            plan.steps[0].command,
            "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 update"
        );
        assert_eq!(
            plan.steps[1].command,
            "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 --no-remove install -y xrdp xorgxrdp dbus-x11"
        );
        assert_eq!(plan.steps[2].command, "sudo systemctl start xrdp.service");
        assert_eq!(plan.steps[3].command, "sudo systemctl enable xrdp.service");
        assert!(plan.steps[0].effect.contains("package metadata"));
        assert!(plan.steps[1].effect.contains("does not remove packages"));
        assert!(plan.steps[2].effect.contains("Starts xrdp now"));
        assert!(plan.steps[3].effect.contains("future boots"));
        assert!(plan.steps.iter().all(|step| step.needs_root));
    }

    #[test]
    fn install_plan_requires_detected_apt_capability() {
        let mut report = verified_ubuntu();
        report.package_manager = Some("unknown".into());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

        report.package_manager = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

        report.package_manager = Some("apt".into());
        report.rdp.installed = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_ok());
    }

    #[test]
    fn package_install_requires_a_complete_scan_and_confirmed_absence() {
        let mut report = verified_ubuntu();
        report.rdp.installed = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

        report.rdp.installed = Some(false);
        report.package_scan_complete = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

        report.package_scan_complete = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_ok());

        report.package_scan_complete = None;
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallDesktop).is_err());
        report.package_scan_complete = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallDesktop).is_ok());
    }

    #[test]
    fn rpm_xrdp_install_requires_repository_evidence_and_omits_unavailable_optional_selinux() {
        let mut report = verified_ubuntu();
        report.os_id = Some("fedora".into());
        report.os_version = Some("45".into());
        report.os_pretty_name = Some("Fedora".into());
        report.package_manager = Some("dnf".into());
        report.rdp.installed = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());

        report.rpm_rdp_package_query_complete = Some(true);
        report.rpm_rdp_available_packages = vec!["xrdp".into(), "xorgxrdp".into()];
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).unwrap();
        assert_eq!(plan.steps.last().unwrap().command, "sudo dnf -y install xrdp xorgxrdp");
    }

    #[test]
    fn builds_only_the_fixed_command_for_each_supported_service_intent() {
        for (intent, summary, command) in [
            (Intent::Start, "Start xrdp", "sudo systemctl start xrdp.service"),
            (Intent::Stop, "Stop xrdp", "sudo systemctl stop xrdp.service"),
            (
                Intent::Restart,
                "Restart xrdp",
                "sudo systemctl restart xrdp.service",
            ),
        ] {
            let plan = build_plan(&verified_ubuntu(), DesktopProtocol::Rdp, intent).unwrap();
            assert_eq!(plan.summary, summary);
            let service_step = plan.steps.iter().find(|step| step.command == command).unwrap();
            assert!(!service_step.effect.is_empty());
            assert!(service_step.needs_root);
            if intent == Intent::Stop {
                let commands: Vec<_> = plan.steps.iter().map(|step| step.command.as_ref()).collect();
                assert_eq!(commands, [
                    "sudo systemctl stop xrdp.service",
                    "sudo systemctl stop xrdp-sesman.service",
                    "sudo setup-end-xrdp-sessions",
                ]);
            }
        }
    }

    #[test]
    fn each_linux_package_profile_produces_fixed_reviewable_commands() {
        use DesktopProtocol::{Rdp, Vnc};
        use Intent::{InstallAndStart, Uninstall};

        for (distro, manager, protocol, install, remove) in [
            ("fedora", "dnf", Rdp, "sudo dnf -y install xrdp xorgxrdp xrdp-selinux", Some("sudo rpm -e xrdp")),
            ("fedora", "dnf", Vnc, "sudo dnf -y install tigervnc-x11-server pulseaudio-utils xclip", Some("sudo rpm -e tigervnc-x11-server")),
            ("amzn", "dnf", Vnc, "sudo dnf -y install tigervnc-server pulseaudio-utils xclip", Some("sudo rpm -e tigervnc-server")),
            ("ol", "dnf", Rdp, "sudo dnf -y install xrdp xorgxrdp xrdp-selinux", Some("sudo rpm -e xrdp")),
            ("ol", "dnf", Vnc, "sudo dnf -y install tigervnc-server pulseaudio-utils xclip", Some("sudo rpm -e tigervnc-server")),
            ("rocky", "dnf", Vnc, "sudo dnf -y install tigervnc-server pulseaudio-utils xclip", Some("sudo rpm -e tigervnc-server")),
            ("rocky", "yum", Rdp, "sudo yum -y install xrdp xorgxrdp xrdp-selinux", Some("sudo rpm -e xrdp")),
            ("opensuse-leap", "zypper", Vnc, "sudo zypper --non-interactive install --no-recommends --no-force-resolution xorg-x11-Xvnc pulseaudio-utils xclip", Some("sudo rpm -e xorg-x11-Xvnc")),
            ("arch", "pacman", Vnc, "sudo pacman -S --needed --noconfirm tigervnc libpulse xclip", Some("sudo pacman -R --noconfirm tigervnc")),
        ] {
            let mut report = ServiceInventoryReport {
                os_id: Some(distro.into()),
                os_version: match distro {
                    "fedora" => Some("45".into()),
                    "rocky" | "ol" => Some("9".into()),
                    "amzn" => Some("2023".into()),
                    "opensuse-leap" => Some("16.1".into()),
                    "alpine" => Some("3.24.4".into()),
                    _ => None,
                },
                enabled_extra_repositories: (distro == "ol").then(|| "ol9_developer_EPEL".into()),
                package_manager: Some(manager.into()),
                package_scan_complete: Some(true),
                ..Default::default()
            };
            if protocol == Rdp && matches!(manager, "dnf" | "yum") {
                report.rpm_rdp_package_query_complete = Some(true);
                report.rpm_rdp_available_packages = vec![
                    "xrdp".into(),
                    "xorgxrdp".into(),
                    "xrdp-selinux".into(),
                ];
            }
            if protocol == Vnc && matches!(manager, "dnf" | "yum") {
                report.rpm_vnc_package_query_complete = Some(true);
                report.rpm_vnc_available_packages = vec![install.split_whitespace().last().unwrap().into()];
            }
            if distro == "opensuse-leap" {
                report.package_scan_complete = Some(true);
                report.installed_packages = vec![super::super::model::InstalledPackage {
                    name: "xorg-x11-Xvnc".into(),
                    version: "1.15.0".into(),
                }];
            }
            let stopped = super::super::model::ServiceInventory {
                installed: Some(false),
                configured_loopback: Some(true),
                unit_present: Some(false),
                manual_process: Some(false),
                listener_scan_complete: true,
                ..Default::default()
            };
            report.rdp = stopped.clone();
            report.vnc = stopped;
            for (intent, expected) in [(InstallAndStart, Some(install)), (Uninstall, remove)] {
                let installed = Some(intent != InstallAndStart);
                report.rdp.installed = installed;
                report.vnc.installed = installed;
                let actual = build_plan(&report, protocol, intent);
                if let Some(expected) = expected {
                    let plan = actual.unwrap();
                    if distro == "opensuse-leap" && protocol == Vnc && intent == InstallAndStart {
                        assert_eq!(plan.steps.len(), 2);
                        assert_eq!(plan.steps[0].command, "sudo zypper --non-interactive install --no-recommends --no-force-resolution --dry-run xorg-x11-Xvnc");
                    } else if let Some(package) = expected.strip_prefix("sudo rpm -e ") {
                        assert_eq!(plan.steps.len(), 2);
                        assert_eq!(plan.steps[0].command, format!("sudo rpm -e --test {package}"));
                    } else {
                        assert_eq!(plan.steps.len(), 1);
                    }
                    assert_eq!(plan.steps.last().unwrap().command, expected);
                    for step in &plan.steps {
                        for (root, password) in [(true, false), (false, false), (false, true)] {
                            assert!(super::super::exec::command_for_step(step, root, password).is_ok());
                        }
                    }
                } else {
                    assert!(actual.is_err());
                }
            }
        }
    }

    #[test]
    fn opensuse_vnc_uninstall_requires_complete_idle_inventory() {
        let mut report = verified_ubuntu();
        report.os_id = Some("opensuse-leap".into());
        report.os_version = Some("16.1".into());
        report.package_manager = Some("zypper".into());
        report.vnc.installed = Some(true);
        report.vnc.unit_present = Some(true);
        report.vnc.unit_active = Some(false);
        report.vnc.unit_enabled = Some(false);
        report.vnc.manual_process = Some(false);
        report.vnc.listener_scan_complete = true;
        report.package_scan_complete = Some(true);
        report.installed_packages.push(super::super::model::InstalledPackage {
            name: "xorg-x11-Xvnc".into(),
            version: "1.16.0".into(),
        });

        let plan = build_plan(&report, DesktopProtocol::Vnc, Intent::Uninstall).unwrap();
        assert_eq!(plan.steps[0].command, "sudo rpm -e --test xorg-x11-Xvnc");
        assert_eq!(plan.steps[1].command, "sudo rpm -e xorg-x11-Xvnc");

        report.vnc.listeners.push(super::super::model::Listener {
            address: "127.0.0.1".into(), port: 5900, process: Some("Xvnc".into()),
            pid: Some(123), owner: Some("desktop".into()),
        });
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Uninstall).is_err());
    }

    #[test]
    fn alpine_rdp_install_uses_registry_packages_and_only_pinned_stable_repositories() {
        let mut report = ServiceInventoryReport {
            os_id: Some("alpine".into()),
            os_version: Some("3.24.4".into()),
            package_manager: Some("apk".into()),
            init_system: Some(InitSystem::OpenRc),
            rdp: super::super::model::ServiceInventory {
                installed: Some(false),
                configured_loopback: Some(true),
                listener_scan_complete: true,
                unit_present: Some(false),
                manual_process: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        let plan = build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert!(plan.steps[0].command.contains("--simulate add xrdp xrdp-openrc"));
        assert!(plan.steps[1].command.contains("add xrdp xrdp-openrc"));
        assert!(plan.steps.iter().all(|step| {
            step.command.contains("/v3.24/main")
                && step.command.contains("/v3.24/community")
                && !step.command.contains("/edge/")
        }));
        report.os_version = Some("3.25.0".into());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::InstallAndStart).is_err());
    }

    #[test]
    fn uses_the_detected_init_for_xrdp_lifecycle_actions() {
        let mut report = verified_ubuntu();
        report.os_id = Some("fedora".into());
        report.os_version = Some("45".into());
        report.package_manager = Some("dnf".into());
        let service = build_plan(&report, DesktopProtocol::Rdp, Intent::Restart).unwrap();
        assert_eq!(service.steps[0].command, "sudo systemctl restart xrdp.service");
        report.rdp.unit_active = Some(true);
        report.rdp.unit_enabled = Some(true);
        report.xrdp_sesman_unit_active = Some(true);
        report.rdp.listeners.push(super::super::model::Listener {
            address: "0.0.0.0".into(),
            port: 3389,
            process: Some("xrdp".into()),
            pid: Some(123),
            owner: Some("alice".into()),
        });
        let active = build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall).unwrap();
        assert!(active.warnings.iter().any(|warning| warning.contains("PID: 123, owner: alice")));
        report.rdp.unit_active = Some(false);
        report.rdp.unit_enabled = Some(false);
        report.rdp.listeners.clear();
        report.xrdp_sesman_unit_active = Some(true);
        report.xrdp_sesman_unit_enabled = Some(true);
        let remove = build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall).unwrap();
        assert_eq!(
            remove.steps.iter().map(|step| step.id).collect::<Vec<_>>(),
            [
                "rpm-removal-check",
                "stop-sesman",
                "disable-sesman",
                "uninstall"
            ]
        );
        assert_eq!(remove.steps[3].command, "sudo rpm -e xrdp");
        assert!(super::super::exec::command_for_step(&remove.steps[0], false, false).is_ok());

        report.os_id = Some("alpine".into());
        report.os_version = Some("3.24.4".into());
        report.package_manager = Some("apk".into());
        report.init_system = Some(InitSystem::OpenRc);
        let service = build_plan(&report, DesktopProtocol::Rdp, Intent::Restart).unwrap();
        assert_eq!(service.steps[0].command, "sudo rc-service xrdp restart");
        report.rdp.unit_active = Some(true);
        report.rdp.unit_enabled = Some(true);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall)
            .unwrap_err()
            .contains("Alpine APK removal transaction"));
        report.rdp.unit_present = Some(false);
        report.rdp.unit_active = Some(false);
        report.rdp.unit_enabled = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Restart).is_err());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Uninstall)
            .unwrap_err()
            .contains("Alpine APK removal transaction"));
    }

    #[test]
    fn refuses_unverified_hosts_and_unverified_mutations() {
        let mut report = verified_ubuntu();
        report.os_id = Some("fedora".into());
        report.os_version = Some("45".into());
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());

        let mut report = verified_ubuntu();
        report.rdp.installed = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
        let mut report = verified_ubuntu();
        report.rdp.unit_present = Some(false);
        assert!(build_plan(&report, DesktopProtocol::Rdp, Intent::Start).is_err());
        assert!(build_plan(&report, DesktopProtocol::Vnc, Intent::Start).is_err());

    }

    #[test]
    fn restore_plan_only_contains_fixed_changes_needed_for_known_prior_state() {
        let report = verified_ubuntu();
        let plan = build_restore_plan(
            &report,
            Some(false),
            Some(true),
            Some(true),
            Some(false),
            Some(true),
        )
        .unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[0].command, "sudo systemctl stop xrdp.service");
        assert_eq!(plan.steps[1].command, "sudo systemctl enable xrdp.service");
        assert!(build_restore_plan(
            &report,
            Some(true),
            Some(false),
            Some(false),
            Some(false),
            None,
        )
        .is_err());
        assert!(build_restore_plan(
            &report,
            Some(false),
            Some(true),
            Some(false),
            Some(false),
            Some(false),
        )
        .is_err());
        assert!(build_restore_plan(
            &report,
            Some(false),
            Some(false),
            Some(true),
            Some(true),
            None,
        )
        .is_ok());
        assert!(build_restore_plan(
            &report,
            None,
            Some(true),
            Some(true),
            Some(false),
            Some(true),
        )
        .is_err());
        assert!(build_restore_plan(
            &report,
            Some(true),
            Some(true),
            Some(true),
            Some(true),
            Some(true),
        )
        .is_err());
        let mut unsupported = report.clone();
        unsupported.os_version = Some("25.10".into());
        assert!(build_restore_plan(
            &unsupported,
            Some(false),
            Some(true),
            Some(true),
            Some(false),
            Some(true)
        )
        .is_err());
    }
}
