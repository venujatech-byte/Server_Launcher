use super::super::credentials::DesktopProtocol;
use super::model::{InitSystem, ServiceInventoryReport};

pub(crate) fn rpm_rdp_packages(report: &ServiceInventoryReport) -> Option<&'static str> {
    super::registry::rpm_rdp_packages(report)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ManualInstructions {
    pub install: Vec<String>,
    pub uninstall: Vec<String>,
    pub start: Vec<String>,
    pub verify: Vec<String>,
    pub note: String,
}

pub(super) fn linux_packages(
    report: &ServiceInventoryReport,
) -> Option<(Option<&'static str>, &'static str, &'static str)> {
    if unsupported_enterprise_linux(report) {
        return None;
    }
    let manager = report.package_manager.as_deref()?;
    let prefix = match manager {
        "apt" => "sudo apt-get install",
        "dnf" => "sudo dnf install",
        "yum" => "sudo yum install",
        "zypper" => "sudo zypper install",
        "pacman" => "sudo pacman -S",
        "apk" => "sudo apk add",
        _ => return linux_package_profile(report.os_id.as_deref()?, manager),
    };
    if let Some((rdp, vnc)) = super::registry::linux_packages(report) {
        return Some((rdp, vnc, prefix));
    }
    linux_package_profile(report.os_id.as_deref()?, manager)
}

pub(super) fn unsupported_enterprise_linux(report: &ServiceInventoryReport) -> bool {
    matches!(
        report.os_id.as_deref(),
        Some("rhel" | "rocky" | "almalinux" | "centos" | "ol")
    ) && report
        .os_version
        .as_deref()
        .and_then(|version| version.split('.').next())
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 10)
}

fn linux_package_profile(
    os_id: &str,
    manager: &str,
) -> Option<(Option<&'static str>, &'static str, &'static str)> {
    Some(match (os_id, manager) {
        ("amzn", "dnf") => (None, "tigervnc-server", "sudo dnf install"),
        ("ubuntu" | "debian" | "kali", "apt") => (
            Some("xrdp"),
            "tigervnc-standalone-server",
            "sudo apt-get install",
        ),
        ("ol", "dnf") => (Some("xrdp"), "tigervnc-server", "sudo dnf install"),
        ("ol", "yum") => (None, "tigervnc-server", "sudo yum install"),
        ("fedora", "dnf") => (Some("xrdp"), "tigervnc-x11-server", "sudo dnf install"),
        ("rocky" | "almalinux" | "rhel" | "centos", "dnf") => {
            (Some("xrdp"), "tigervnc-server", "sudo dnf install")
        }
        ("rocky" | "almalinux" | "rhel" | "centos", "yum") => {
            (Some("xrdp"), "tigervnc-server", "sudo yum install")
        }
        ("opensuse-tumbleweed" | "opensuse-leap" | "opensuse" | "sles", "zypper") => {
            (Some("xrdp"), "xorg-x11-Xvnc", "sudo zypper install")
        }
        ("arch", "pacman") => (None, "tigervnc", "sudo pacman -S"),
        ("alpine", "apk") => (Some("xrdp"), "tigervnc", "sudo apk add"),
        _ => return None,
    })
}

include!("manual/removal.rs");

pub(crate) fn instructions(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    port: u16,
) -> Option<ManualInstructions> {
    use super::registry::{resolve, Release};

    let mut instructions = legacy_instructions(report, protocol, port)?;
    let status = match resolve(report) {
        Release::Listed => "Installer registry: release listed, provisioning unverified.",
        Release::Unsupported => "Installer registry: unsupported or unlisted release.",
        Release::Unknown => "Installer registry: release could not be identified.",
    };
    instructions.note.push(' ');
    instructions.note.push_str(status);
    if report.os_id.as_deref() == Some("alpine")
        && resolve(report) == Release::Listed
        && report.init_system == Some(InitSystem::OpenRc)
    {
        if let Some(packages) = super::registry::apk_server_packages(report, protocol) {
            let installed_packages = packages
                .iter()
                .filter(|package| {
                    report
                        .installed_packages
                        .iter()
                        .any(|installed| &installed.name == *package)
                })
                .cloned()
                .collect::<Vec<_>>();
            let mut packages = packages.join(" ");
            if protocol == DesktopProtocol::Vnc {
                packages.push_str(" pulseaudio-utils");
            }
            let prefix = format!("sudo {}", super::registry::ALPINE_APK_PREFIX);
            instructions.install = vec![
                format!("{prefix} --simulate add {packages}"),
                format!("{prefix} add {packages}"),
            ];
            if report.package_scan_complete == Some(true) && !installed_packages.is_empty() {
                let installed_packages = installed_packages.join(" ");
                let service = match protocol {
                    DesktopProtocol::Rdp => "xrdp",
                    DesktopProtocol::Vnc => "vncserver",
                };
                instructions.uninstall = vec![
                    format!("sudo rc-service {service} status"),
                    format!("sudo rc-service {service} stop"),
                    format!("sudo rc-update del {service}"),
                    format!("sudo apk --no-network --simulate del {installed_packages}"),
                    format!("sudo apk --no-network del {installed_packages}"),
                ];
            }
        }
    }
    if protocol == DesktopProtocol::Vnc
        && matches!(
            report.os_id.as_deref(),
            Some("opensuse-leap" | "opensuse-tumbleweed")
        )
        && resolve(report) == Release::Listed
    {
        instructions.start.clear();
        instructions.verify = vec![
            "systemctl list-unit-files '*vnc*' --no-pager".into(),
            "systemctl status xvnc.socket --no-pager".into(),
            "systemctl cat xvnc.socket".into(),
            "ss -ltn".into(),
        ];
        instructions.note.push_str(" openSUSE VNC session setup and service lifecycle are manual because releases provide different models: xvnc.socket can create one-time sessions, while persistent sessions are managed through the desktop VNC session manager. The Xvnc package itself can be installed or removed experimentally from the configured repositories after the component action's transaction and idle-host checks. Inspect the installed unit and configuration before enabling either service model. Confirm the listener binds only to loopback and connect through the SSH tunnel; do not open firewall ports. These instructions do not change service state. See the openSUSE reference manual: https://doc.opensuse.org/documentation/leap/reference/single-html/book-reference/");
    }
    if protocol == DesktopProtocol::Vnc
        && report.os_id.as_deref() == Some("fedora")
        && report.init_system == Some(InitSystem::Systemd)
        && resolve(report) == Release::Listed
        && port == 5901
    {
        instructions.note.push_str(" For display :1, back up /etc/tigervnc/vncserver.users and add :1=YOUR_USER only if the display is unassigned. Use a regular desktop account. As that user, set session=xfce and localhost in ~/.config/tigervnc/config after checking that /usr/share/xsessions/xfce.desktop exists. Review the mandatory settings in /etc/tigervnc/vncserver-config-mandatory and any systemd overrides before starting. Run vncpasswd as the desktop user. Then start vncserver@:1.service and verify every listener on port 5901 is loopback before connecting through SSH. For removal, save open work and stop and disable vncserver@:1.service and any active xvnc.socket before reviewing package removal.");
        instructions
            .start
            .push("sudo systemctl start vncserver@:1.service".into());
        instructions
            .verify
            .insert(0, "systemctl status vncserver@:1.service --no-pager".into());
    }
    if protocol == DesktopProtocol::Vnc
        && matches!(
            report.os_id.as_deref(),
            Some("almalinux" | "rocky" | "centos" | "ol")
        )
        && matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
        && report.init_system == Some(InitSystem::Systemd)
        && resolve(report) == Release::Listed
        && port == 5901
    {
        let user_config = report.vnc.version.as_deref().and_then(|version| {
            let mut parts = version.split('.');
            let major = parts.next()?.parse::<u32>().ok()?;
            let minor = parts.next()?.parse::<u32>().ok()?;
            Some(if major > 1 || (major == 1 && minor >= 14) {
                "$HOME/.config/tigervnc/config"
            } else {
                "$HOME/.vnc/config"
            })
        });
        instructions
            .start
            .push("sudo systemctl enable --now vncserver@:1.service".into());
        instructions
            .verify
            .insert(0, "systemctl status vncserver@:1.service --no-pager".into());
        instructions.note.push_str(" For display :1, back up /etc/tigervnc/vncserver.users and map the regular desktop user only if :1 is unassigned. Set the VNC password as that user. Configure session=xfce and localhost in ");
        instructions.note.push_str(user_config.unwrap_or(
            "the TigerVNC user config path documented by the installed package (legacy ~/.vnc/config or XDG ~/.config/tigervnc/config)",
        ));
        instructions.note.push_str(" after checking that the XFCE session entry exists. Review /etc/tigervnc/vncserver-config-mandatory and `systemctl cat vncserver@.service`; do not start if either overrides localhost binding. Do not open firewall ports: connect through the SSH tunnel and verify the 5901 listener is loopback-only. On SELinux systems, inspect the created config and password file labels and resolve any AVC denial using the distribution guidance before retrying. To stop the session, use `sudo systemctl stop vncserver@:1.service`; review the package removal plan separately.");
    }
    if protocol == DesktopProtocol::Vnc
        && report.os_id.as_deref() == Some("amzn")
        && resolve(report) == Release::Listed
    {
        instructions.note.push_str(" Amazon's GNOME desktop recipe requires AL2023.7 or later. Follow the AWS GNOME guide and install the Desktop DNF group before configuring TigerVNC. Preserve existing display assignments in /etc/tigervnc/vncserver.users. Set session=gnome and localhost in the documented TigerVNC configuration, review overrides, and set the password as the regular desktop user. Verify loopback binding and connect through SSH. See https://docs.aws.amazon.com/linux/al2023/ug/vnc-configuration-al2023.html.");
        if report.init_system == Some(InitSystem::Systemd) && port == 5901 {
            instructions
                .verify
                .insert(0, "systemctl status vncserver@:1.service --no-pager".into());
        }
    }
    if protocol == DesktopProtocol::Vnc && report.os_id.as_deref() == Some("alpine") {
        instructions
            .verify
            .insert(0, "rc-service vncserver status".into());
        instructions
            .start
            .push("vncserver :1 -localhost yes -geometry 1920x1080 -depth 24".into());
        instructions.verify.insert(1, "vncserver -list".into());
        instructions.note.push_str(" The tigervnc-openrc package provides /etc/init.d/vncserver and /etc/conf.d/vncserver. Its init script runs `/usr/bin/vncserver $VNC_DISPLAY` as `$VNC_USER:$VNC_GROUP`; the packaged conf defaults VNC_DISPLAY to :1 and VNC_USER/VNC_GROUP to root. Before using the service, edit the conf as an administrator to select the regular desktop user's name and primary group, confirm the display is :1, and review the init script and effective localhost setting. The app does not change this root-owned service configuration. The manual fallback starts a per-user server directly, so do not run both methods for display :1. The generated user config requests session=xfce and localhost. Confirm `xfce.desktop` exists under /usr/share/xsessions, set a password as the regular desktop user, and verify that the listener binds only to loopback before connecting through SSH. Before removal, save session work, stop active instances and remove the service from runlevels only if enabled. The generated uninstall commands use only installed packages from the VNC registry set; inspect APK's simulation and stop if it proposes removing anything beyond this component or anything you still need.");
    }
    if resolve(report) == Release::Listed
        && protocol == DesktopProtocol::Rdp
        && super::registry::apt_server_packages(report, DesktopProtocol::Rdp).is_some()
    {
        instructions.note.push_str(" For XFCE, confirm that the installed xrdp startup script invokes Xsession and allows user startup files. As the regular desktop user, review any existing ~/.xsession or ~/.Xsession before editing it. The XFCE startup script should run exec xfce4-session. Then verify by signing in through the SSH tunnel.");
    }
    if protocol == DesktopProtocol::Rdp
        && rpm_rdp_packages(report).is_some()
        && report.init_system == Some(InitSystem::Systemd)
    {
        instructions.verify.insert(0, "grep -F '/etc/X11/xinit/Xsession' /etc/xrdp/startwm.sh && grep -F '$HOME/.Xclients' /etc/X11/xinit/Xsession".into());
        instructions
            .verify
            .insert(1, "test -x \"$HOME/.Xclients\"".into());
        instructions.note.push_str(" Fedora and RHEL-family xrdp startwm scripts can use /etc/X11/xinit/Xsession. Where the installed Xsession contains the ~/.Xclients handoff, create an executable ~/.Xclients for XFCE only after confirming ~/.xsession, ~/.Xsession and ~/.Xclients do not already exist. Create it as the regular desktop user with a shebang and `exec xfce4-session`, mode 700. This file can also affect other X11 logins for the user. Then sign in through the SSH tunnel and verify XFCE starts. Setup checks the installed handoff before offering this action.");
    }
    if protocol == DesktopProtocol::Rdp
        && matches!(
            report.os_id.as_deref(),
            Some("opensuse-leap" | "opensuse-tumbleweed")
        )
        && report.package_manager.as_deref() == Some("zypper")
        && report.init_system == Some(InitSystem::Systemd)
        && resolve(report) == Release::Listed
    {
        instructions.verify.insert(
            0,
            "grep -E '/etc/X11/xdm/Xsession|/usr/etc/X11/xdm/Xsession' /etc/xrdp/startwm.sh".into(),
        );
        instructions.verify.insert(1, "grep -F '$HOME/.xsession' /etc/X11/xdm/Xsession 2>/dev/null || grep -F '$HOME/.xsession' /usr/etc/X11/xdm/Xsession 2>/dev/null".into());
        instructions
            .verify
            .insert(2, "test -x \"$HOME/.xsession\"".into());
        instructions.note.push_str(" On listed openSUSE releases, the upstream xrdp startwm script can source either /etc/X11/xdm/Xsession or /usr/etc/X11/xdm/Xsession. Verify the installed handler contains the user's ~/.xsession handoff before creating an executable ~/.xsession with `exec xfce4-session`, mode 700. Review and preserve any existing ~/.xsession, ~/.Xsession or ~/.Xclients first. This can affect other X11 logins for the user. Setup refuses to create the file unless the installed scripts confirm the handoff.");
    }
    if protocol == DesktopProtocol::Rdp
        && report.os_id.as_deref() == Some("alpine")
        && report.package_manager.as_deref() == Some("apk")
        && report.init_system == Some(InitSystem::OpenRc)
        && resolve(report) == Release::Listed
    {
        instructions.verify.insert(
            0,
            "grep -F '/etc/X11/xinit/xinitrc' /etc/xrdp/startwm.sh".into(),
        );
        instructions.verify.insert(
            1,
            "grep -E '\\$HOME/\\.(xsession|xinitrc)|~/\\.(xsession|xinitrc)' /etc/X11/xinit/xinitrc"
                .into(),
        );
        instructions.note.push_str(" The pinned Alpine 3.24 stable recipe installs xrdp and xrdp-openrc from Main and Community; the stable Community index does not list xorgxrdp, so do not mix Edge to obtain it. APK removal is manual: stop active sessions, remove the service from runlevels only if enabled, inspect the simulation, and stop if APK proposes removing packages beyond this component or anything you still need. On listed Alpine releases, Setup can configure the regular SSH user's XFCE startup only when the installed xrdp startwm.sh invokes /etc/X11/xinit/xinitrc and that script explicitly hands off to ~/.xsession or ~/.xinitrc. It chooses only the confirmed file, refuses existing session files (including symlinks), and creates it exclusively with mode 700. If either handoff is absent or differs, use the manual path and do not overwrite another session configuration. Verify the session by signing in through the SSH tunnel; service startup remains a separate OpenRC action. This setup is experimental and has not been verified on a disposable Alpine VM.");
    }
    if protocol == DesktopProtocol::Rdp && report.xrdp_ssl_cert_member == Some(false) {
        instructions.note.push_str(" The packaged XRDP key path resolves to the distribution's default ssl-cert key, but the xrdp account is outside the ssl-cert group. If xrdp.ini uses this key and local policy permits granting access to ssl-cert keys, run sudo adduser xrdp ssl-cert. Restart XRDP after saving session work, then verify TLS through the SSH tunnel.");
        instructions.verify.push("id -nG xrdp".into());
    }
    if protocol == DesktopProtocol::Rdp
        && linux_packages(report).is_some()
        && report.rdp.configured_loopback != Some(true)
    {
        instructions.note.push_str(" Before installing or updating xrdp, use your distribution's service-start controls so the package cannot start an unconfigured listener. Review the installed xrdp.ini examples and configure a single IPv4 loopback listener (for example port=tcp://127.0.0.1:3389 in [Globals] where supported). Review service overrides, confirm the actual listener, and connect through the SSH tunnel.");
    }
    if protocol == DesktopProtocol::Rdp && report.xrdp_audio_installed == Some(true) {
        instructions.note.push_str(" To test playback, enable audio in the RDP client, sign out of the remote desktop, then start a new login through the SSH tunnel. Select the xrdp output in the remote sound settings and play a known audio file. Confirm that it can be heard on the client.");
    }
    if protocol == DesktopProtocol::Rdp
        && report.rdp.installed == Some(true)
        && report.os_id.as_deref() != Some("windows")
    {
        instructions.note.push_str(" For audio, sign in as the intended desktop user over RDP and run pactl info in that desktop. In Server Name, look for PulseAudio on PipeWire or native PulseAudio. Choose the corresponding xrdp module from your release's repositories only after confirming the sound server. If pactl cannot connect, check the desktop sound service first. After installation, sign out and reconnect to test playback. Setup scans the SSH account's sound server, which can differ from the RDP desktop.");
    }
    if protocol == DesktopProtocol::Vnc && report.os_id.as_deref() != Some("windows")
        && !unsupported_enterprise_linux(report)
    {
        if let Some(command) = super::plan::vnc_clipboard_package_command(report) {
            instructions.install.push(command.into());
        }
        instructions.note.push_str(" For VNC image clipboard sharing, install xclip on the remote X11 host, connect over SSH as the VNC desktop user, and enable the clipboard button in the viewer. Screenshots copied to the remote clipboard can then be pasted on this PC.");
    }
    Some(instructions)
}

include!("manual/legacy.rs");
include!("manual/tests.rs");
