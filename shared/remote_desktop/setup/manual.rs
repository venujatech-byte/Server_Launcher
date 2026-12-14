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

/// Copyable guidance for removal paths that need a human to inspect the host.
pub(crate) fn xfce_uninstall_commands(report: &ServiceInventoryReport) -> Vec<String> {
    let removal = match report.package_manager.as_deref() {
        Some("apt") => "sudo apt-get -s -o APT::Get::AutomaticRemove=false remove PACKAGE\nsudo apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove PACKAGE",
        Some("dnf" | "yum") => "sudo rpm -e --test PACKAGE\nsudo rpm -e PACKAGE",
        Some("zypper") => "sudo zypper remove --dry-run PACKAGE\nsudo zypper remove PACKAGE",
        Some("pacman") => "sudo pacman -R --print PACKAGE\nsudo pacman -R PACKAGE",
        Some("apk") => "# Check the APK world file and select the installed XFCE world entry.\nsudo apk del --simulate PACKAGE\nsudo apk del PACKAGE",
        _ if report.os_id.as_deref() == Some("gentoo") => "ls -d /var/db/pkg/xfce-base/* 2>/dev/null\nsudo emerge --pretend --verbose --depclean PACKAGE",
        _ => return Vec::new(),
    };
    let installed = super::model::XFCE_REMOVAL_PACKAGES.iter().copied()
        .filter(|package| report.installed_packages.iter().any(|entry| entry.name == *package))
        .collect::<Vec<_>>().join(" ");
    vec![
        "pgrep -a -x xfce4-session".into(),
        format!("# Detected XFCE package names: {installed}\n# Replace PACKAGE with only the installed XFCE packages you have approved. Run the preview separately.\n{removal}"),
        "command -v startxfce4 xfce4-session xfce4-panel xfdesktop xfwm4".into(),
    ]
}

pub(crate) fn uninstall_instructions(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> (&'static str, Vec<String>) {
    let rdp = protocol == DesktopProtocol::Rdp;
    let note = "Save session work and connect over SSH or the host console first. Review each transaction. Keep SSH, XFCE, other desktops, and unrelated packages. Configuration and password cleanup are separate. For a source build, identify the original installer or build manifest and review its documented uninstall procedure.";
    let mut commands: Vec<&str> = Vec::new();
    if report.os_id.as_deref() == Some("windows") {
        if rdp {
            return ("Disable incoming Remote Desktop from an administrator console. TermService is built in. Optional RDS roles on Windows Server require a separate deployment review.", vec![
                r#"Set-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server' -Name fDenyTSConnections -Value 1"#.into(),
                "Get-Service -Name TermService".into(),
                r#"Get-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server' -Name fDenyTSConnections"#.into(),
            ]);
        }
        return ("Inspect the installed product and its service. Stop only the confirmed TigerVNC service, then use Installed apps, Programs and Features, or the verified vendor uninstaller. Registry uninstall strings are inventory only.", vec![
            r#"Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match 'TigerVNC' } | Select-Object DisplayName,Publisher,UninstallString"#.into(),
            r#"Get-CimInstance Win32_Service | Where-Object { $_.Name -match 'vnc' } | Select-Object Name,State,PathName"#.into(),
            "winget list --name TigerVNC".into(),
            "# If WinGet identifies the installed package, replace the placeholder with its exact ID.\nwinget uninstall --id '<DETECTED_ID>' --exact".into(),
        ]);
    }

    match report.init_system {
        Some(InitSystem::Systemd) if rdp => commands.push(
            "# Disable and stop only units that are present.\nsystemctl list-unit-files 'xrdp*'\nsudo systemctl disable --now xrdp.service\nsudo systemctl disable --now xrdp-sesman.service",
        ),
        Some(InitSystem::Systemd) => commands.push(
            "# Confirm TigerVNC ownership, stop any socket activation first, then stop each actual instance.\nsystemctl list-unit-files --no-pager | grep -Ei 'vnc'\nsystemctl list-units --all --no-pager | grep -Ei 'vnc'\n# Replace UNIT with the confirmed unit name.\nsudo systemctl disable --now UNIT",
        ),
        Some(InitSystem::OpenRc) => commands.push(
            "# Use the confirmed service name and each runlevel shown. Run as root if sudo is unavailable.\nrc-status -a\nrc-update show\nsudo rc-service SERVICE stop\nsudo rc-update del SERVICE RUNLEVEL",
        ),
        _ => {}
    }
    if !rdp {
        commands.push("# Run as the session owner and use the actual display. Use tigervncserver if that is the installed wrapper.\nvncserver -list\nvncserver -kill :DISPLAY");
    }
    let inventory = match report.package_manager.as_deref() {
        Some("apt") => r#"dpkg-query -W -f='${db:Status-Abbrev} ${binary:Package}\n'"#,
        Some("dnf" | "yum" | "zypper") => "rpm -qa --qf '%{NAME}\\n'",
        Some("pacman") => "pacman -Qq",
        Some("apk") => "apk info",
        _ => "",
    };
    let pattern = if rdp { "xrdp|xorgxrdp" } else { "tigervnc|xorg-x11-Xvnc" };
    let mut rendered: Vec<String> = commands.into_iter().map(str::to_owned).collect();
    if !inventory.is_empty() {
        rendered.push(format!("{inventory} | grep -E '(^| )({pattern})([-:]|$)'"));
    }
    let remove = match report.package_manager.as_deref() {
        Some("apt") => "sudo apt-get -s remove PACKAGE\nsudo apt-get remove PACKAGE",
        Some("dnf") => "sudo dnf remove --noautoremove PACKAGE",
        Some("yum") => "sudo rpm -e --test PACKAGE\nsudo rpm -e PACKAGE",
        Some("zypper") => "sudo zypper --dry-run remove PACKAGE\nsudo zypper remove PACKAGE",
        Some("pacman") => "sudo pacman -R PACKAGE",
        Some("apk") => "sudo apk del --simulate PACKAGE\nsudo apk del PACKAGE",
        _ if report.os_id.as_deref() == Some("gentoo") => {
            if rdp {
                "ls -d /var/db/pkg/*/xrdp-* /var/db/pkg/*/xorgxrdp-* 2>/dev/null\nsudo emerge --ask --depclean PACKAGE"
            } else {
                "ls -d /var/db/pkg/*/tigervnc-* 2>/dev/null\nsudo emerge --ask --depclean net-misc/tigervnc"
            }
        }
        _ => "",
    };
    if !remove.is_empty() {
        rendered.push(format!("# Use only confirmed installed package names for this component. Replace PACKAGE before running.\n{remove}"));
    }
    rendered.push(if rdp {
        "command -v xrdp xrdp-sesman\nsudo ss -ltnp"
    } else {
        "command -v Xtigervnc Xvnc vncserver tigervncserver\nsudo ss -ltnp"
    }.into());
    (note, rendered)
}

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

fn legacy_instructions(
    report: &ServiceInventoryReport,
    protocol: DesktopProtocol,
    port: u16,
) -> Option<ManualInstructions> {
    if port == 0 {
        return None;
    }
    let os_id = report.os_id.as_deref();
    if unsupported_enterprise_linux(report) {
        return Some(ManualInstructions {
            install: vec![],
            uninstall: vec![],
            start: vec![],
            verify: vec![],
            note: "Unsupported version for the xrdp and TigerVNC installer. Consult your distribution's GNOME Remote Desktop (RDP) documentation.".into(),
        });
    }
    if os_id == Some("windows") {
        let mut verify_openssh = vec![
            "Get-WindowsCapability -Online -Name OpenSSH.Server* | Select-Object Name, State"
                .into(),
            "Get-Service sshd -ErrorAction SilentlyContinue".into(),
        ];
        return Some(match protocol {
            DesktopProtocol::Rdp => ManualInstructions {
                install: vec![],
                uninstall: vec![],
                start: vec!["Start-Process ms-settings:remotedesktop".into()],
                verify: {
                    verify_openssh.extend([
                    "Get-Service TermService".into(),
                    r#"Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp' -Name UserAuthentication"#.into(),
                    format!("Get-NetTCPConnection -State Listen -LocalPort {port}"),
                    ]);
                    verify_openssh
                },
                note: "Setup requires OpenSSH Server (sshd) installed, running and reachable before it can scan this host. From an administrator PowerShell console, if the OpenSSH Server capability is absent, review and install it with Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0, then run Set-Service sshd -StartupType Automatic and Start-Service sshd. Verify Get-Service sshd and the SSH listener before reconnecting. Windows may create a firewall rule during capability installation. Review it under existing firewall policy. Server Launcher does not change firewall rules. Before enabling or starting Remote Desktop in Windows Settings, have an administrator confirm that effective firewall and network policy block direct RDP access and that the SSH tunnel can reach loopback. Leave RDP disabled if tunnel-only access cannot be established. Rescan after enabling. Keep Network Level Authentication enabled. Group Policy can override local settings. Windows Home cannot host Microsoft Remote Desktop.".into(),
            },
            DesktopProtocol::Vnc => ManualInstructions {
                install: vec![],
                uninstall: vec![],
                start: vec![],
                verify: {
                    verify_openssh.push(
                        "Get-Service -Name tvnserver,uvnc_service,vncserver,winvnc,TigerVNC -ErrorAction SilentlyContinue"
                            .into(),
                    );
                    verify_openssh.push(format!("Get-NetTCPConnection -State Listen -LocalPort {port}"));
                    verify_openssh
                },
                note: "Setup requires OpenSSH Server (sshd) installed, running and reachable before it can scan this host. From an administrator PowerShell console, if the OpenSSH Server capability is absent, review and install it with Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0, then run Set-Service sshd -StartupType Automatic and Start-Service sshd. Verify Get-Service sshd and the SSH listener before reconnecting. Windows may create a firewall rule during capability installation. Review it under existing firewall policy. Server Launcher does not change firewall rules. Install VNC only from its vendor's official source; verify the publisher signature before running the installer. Configure a unique VNC password and loopback-only listening where the server supports it, then use the SSH tunnel. Confirm the service and listener with the verification commands. To remove it, stop the identified service from Server Launcher, then use that vendor's documented uninstaller and rescan. Server Launcher does not automate third-party VNC installation or removal.".into(),
            },
        });
    }
    let Some(manager) = report.package_manager.as_deref() else {
        return Some(unsupported_linux_instructions(report));
    };
    let exact_profile = linux_packages(report);
    let inferred_profile = report.os_like.as_deref().and_then(|os_like| {
        os_like
            .split_ascii_whitespace()
            .find_map(|like| linux_package_profile(like, manager))
    });
    let inferred_from_os_like = exact_profile.is_none() && inferred_profile.is_some();
    let Some((rdp_package, vnc_package, install_prefix)) = exact_profile.or(inferred_profile)
    else {
        return Some(unsupported_linux_instructions(report));
    };
    let mut install = Vec::new();
    if manager == "apt" {
        install.push("sudo apt-get update".into());
    }
    if let Some(packages) = (protocol == DesktopProtocol::Rdp)
        .then(|| super::registry::rpm_rdp_install_packages(report))
        .flatten()
    {
        install.push(format!("{install_prefix} {packages}"));
    } else if let Some(packages) = super::registry::apt_server_packages(report, protocol) {
        install.push(format!(
            "sudo apt-get --no-remove install {}",
            packages.join(" ")
        ));
    } else if let Some(package) = match protocol {
        DesktopProtocol::Rdp => rdp_package,
        DesktopProtocol::Vnc => Some(vnc_package),
    } {
        install.push(format!("{install_prefix} {package}"));
    }
    if protocol == DesktopProtocol::Vnc && manager != "apt" {
        let audio = if manager == "pacman" { "libpulse" } else { "pulseaudio-utils" };
        install.push(format!("{install_prefix} {audio}"));
    }
    let listener = format!("ss -ltn | grep ':{port} '");
    if manager != "apt" {
        return Some(match protocol {
            DesktopProtocol::Rdp => {
                let (start, status) = match report.init_system {
                    Some(InitSystem::Systemd) => (
                        "sudo systemctl start xrdp.service",
                        "systemctl status xrdp.service",
                    ),
                    Some(InitSystem::OpenRc) => {
                        ("sudo rc-service xrdp start", "rc-service xrdp status")
                    }
                    _ => ("", ""),
                };
                ManualInstructions {
                    install,
                    uninstall: vec![],
                    start: (!start.is_empty())
                        .then(|| start.into())
                        .into_iter()
                        .collect(),
                    verify: (!status.is_empty())
                        .then(|| status.into())
                        .into_iter()
                        .chain([listener])
                        .collect(),
                    note: if rpm_rdp_packages(report).is_some()
                        && super::registry::rpm_rdp_install_packages(report).is_none()
                    {
                        "Setup could not confirm the XRDP packages in the local DNF/YUM cache. Refresh package metadata and scan again; for manual installation, check xrdp, xorgxrdp and xrdp-selinux availability before installing. Configure a desktop backend before starting xrdp.".into()
                    } else if inferred_from_os_like {
                        "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. Configure a desktop backend before starting xrdp.".into()
                    } else if os_id == Some("arch") {
                        "Review the Arch User Repository xrdp package before installing it. Configure a desktop backend before starting xrdp.".into()
                    } else {
                        "Confirm xrdp is available in the repositories configured for this release. RHEL-family systems may require an administrator-approved EPEL repository. Configure a desktop backend before starting xrdp.".into()
                    },
                }
            }
            DesktopProtocol::Vnc => ManualInstructions {
                install,
                uninstall: vec![],
                start: (manager != "zypper")
                    .then(|| "vncpasswd".into())
                    .into_iter()
                    .collect(),
                verify: vec![listener],
                note: if inferred_from_os_like {
                    "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. Configure TigerVNC for the intended desktop user and bind it to loopback.".into()
                } else {
                    "Use the distribution's TigerVNC setup instructions to map a display to the intended desktop user and bind it to loopback. Set the password as that user. If ss is unavailable, use the Service Manager scan to check the listener.".into()
                },
            },
        });
    }

    Some(match protocol {
        DesktopProtocol::Rdp => ManualInstructions {
            install,
            uninstall: vec![],
            start: vec!["sudo systemctl start xrdp.service".into()],
            verify: vec![
                "systemctl status xrdp.service --no-pager".into(),
                format!("ss -ltn | grep ':{port}'"),
            ],
            note: if inferred_from_os_like {
                "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. A graphical desktop session is required.".into()
            } else {
                "A graphical desktop session is required. xrdp uses its configured port (normally 3389); review your installed xrdp.ini before changing a custom port. The app will not change firewall or cloud security rules.".into()
            },
        },
        DesktopProtocol::Vnc => {
            let display = port
                .checked_sub(5900)
                .filter(|display| (1..=99).contains(display))
                .unwrap_or(1);
            ManualInstructions {
                install,
                uninstall: vec![],
                start: vec![
                    "vncpasswd".into(),
                    format!("vncserver :{display} -rfbport {port} -localhost yes -geometry 1920x1080 -depth 24"),
                ],
                verify: vec![
                    "vncserver -list".into(),
                    format!("ss -ltn | grep ':{port}'"),
                ],
                note: if inferred_from_os_like {
                    "Package names are suggested from this distribution's ID_LIKE family. Confirm they exist in the configured repositories before copying. Run as the intended desktop user, not root, and bind the server to loopback.".into()
                } else {
                    "Run as the intended desktop user, not root. Classic VNC passwords use at most eight bytes. The SSH tunnel is recommended; this server is bound to localhost. A desktop startup script may be needed for a usable session.".into()
                },
            }
        }
    })
}

fn unsupported_linux_instructions(report: &ServiceInventoryReport) -> ManualInstructions {
    let os_name = report
        .os_pretty_name
        .as_deref()
        .or(report.os_id.as_deref())
        .unwrap_or("unknown Linux distribution");
    let os_id = report.os_id.as_deref().unwrap_or("unknown");
    let package_manager = report.package_manager.as_deref().unwrap_or("unknown");
    let note = super::registry::manual_note(report)
        .map(|note| format!("{note} No reviewed automatic package profile is available for this release.",))
        .unwrap_or_else(|| format!(
            "No reviewed package profile is available for {os_name} (ID {os_id}, package manager {package_manager}). Follow this distribution's xrdp or TigerVNC documentation; the app will not guess package or service commands. Rescan after making the change."
        ));
    ManualInstructions {
        install: Vec::new(),
        uninstall: Vec::new(),
        start: Vec::new(),
        verify: Vec::new(),
        note,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enterprise_linux_10_and_newer_are_manual_only() {
        use crate::remote_desktop::setup::plan::{build_plan, Intent};

        for id in ["rhel", "rocky", "almalinux", "centos", "ol"] {
            for version in ["10", "10.1", "11"] {
                let mut report = profile(id, "dnf", InitSystem::Systemd);
                report.os_version = Some(version.into());
                for protocol in [DesktopProtocol::Rdp, DesktopProtocol::Vnc] {
                    assert!(build_plan(&report, protocol, Intent::InstallAndStart).is_err());
                    let manual = instructions(&report, protocol, 3389).unwrap();
                    assert!(manual.install.is_empty());
                    assert!(manual.note.contains("GNOME Remote Desktop"));
                }
            }
        }
    }

    #[test]
    fn windows_manual_guides_explain_openssh_prerequisite_and_firewall_boundary() {
        let mut report = profile("windows", "powershell", InitSystem::Other);
        report.os_version = Some("26200".into());
        for protocol in [DesktopProtocol::Rdp, DesktopProtocol::Vnc] {
            let manual = instructions(&report, protocol, 3389).unwrap();
            assert!(manual.note.contains("OpenSSH Server (sshd)"));
            assert!(manual.note.contains("Add-WindowsCapability"));
            assert!(manual.note.contains("does not change firewall rules"));
            assert!(manual
                .verify
                .iter()
                .any(|command| command.contains("Get-Service sshd")));
            assert!(manual
                .verify
                .iter()
                .any(|command| command.contains("OpenSSH.Server")));
            if protocol == DesktopProtocol::Vnc {
                assert!(manual.note.contains("publisher signature"));
                assert!(manual.note.contains("documented uninstaller"));
                assert!(manual
                    .verify
                    .iter()
                    .any(|command| command.contains("Get-Service -Name tvnserver")));
            }
        }
    }

    fn profile(os: &str, manager: &str, init: InitSystem) -> ServiceInventoryReport {
        ServiceInventoryReport {
            os_id: Some(os.into()),
            package_manager: Some(manager.into()),
            init_system: Some(init),
            ..Default::default()
        }
    }

    #[test]
    fn fedora_service_guide_requires_a_listed_release_and_default_port() {
        let mut report = profile("fedora", "dnf", InitSystem::Systemd);
        report.os_version = Some("45".into());
        let guide = instructions(&report, DesktopProtocol::Vnc, 5901).unwrap();
        assert!(guide.note.contains("vncserver-config-mandatory"));
        assert!(guide
            .start
            .iter()
            .any(|command| command.contains("vncserver@:1.service")));
        for port in [5902, 5999] {
            let guide = instructions(&report, DesktopProtocol::Vnc, port).unwrap();
            assert!(!guide
                .start
                .iter()
                .any(|command| command.contains("vncserver@:1.service")));
        }
        report.os_version = Some("43".into());
        let guide = instructions(&report, DesktopProtocol::Vnc, 5901).unwrap();
        assert!(!guide
            .start
            .iter()
            .any(|command| command.contains("vncserver@:1.service")));
    }

    #[test]
    fn rhel_vnc_manual_uses_versioned_config_path_and_keeps_firewall_closed() {
        let mut report = profile("rocky", "dnf", InitSystem::Systemd);
        report.os_version = Some("9.6".into());
        report.vnc.version = Some("1.13.1-4.el9".into());
        let legacy = instructions(&report, DesktopProtocol::Vnc, 5901).unwrap();
        assert!(legacy.note.contains("$HOME/.vnc/config"));
        assert!(legacy.note.contains("do not open firewall ports"));
        assert!(legacy
            .start
            .iter()
            .any(|command| command.contains("vncserver@:1.service")));

        report.vnc.version = Some("1.14.1-2.el9".into());
        let xdg = instructions(&report, DesktopProtocol::Vnc, 5901).unwrap();
        assert!(xdg.note.contains("$HOME/.config/tigervnc/config"));

        report.vnc.version = None;
        let unknown = instructions(&report, DesktopProtocol::Vnc, 5901).unwrap();
        assert!(unknown
            .note
            .contains("path documented by the installed package"));
    }

    #[test]
    fn rpm_rdp_manual_explains_the_xclients_handoff_only_for_listed_releases() {
        for (id, version, manager) in [
            ("fedora", "45", "dnf"),
            ("almalinux", "9.6", "dnf"),
            ("rocky", "8.10", "yum"),
            ("centos", "9", "dnf"),
            ("ol", "8.10", "dnf"),
        ] {
            let mut report = profile(id, manager, InitSystem::Systemd);
            report.os_version = Some(version.into());
            if id == "centos" {
                report.os_pretty_name = Some("CentOS Stream 9".into());
            }
            let guide = instructions(&report, DesktopProtocol::Rdp, 3389).unwrap();
            assert!(guide.note.contains("~/.Xclients"), "{id} {version}");
            assert!(guide.note.contains("exec xfce4-session"));
            assert!(guide
                .verify
                .iter()
                .any(|command| command.contains("$HOME/.Xclients")));
        }

        let mut unsupported = profile("rocky", "dnf", InitSystem::Systemd);
        unsupported.os_version = Some("10".into());
        let guide = instructions(&unsupported, DesktopProtocol::Rdp, 3389).unwrap();
        assert!(!guide.note.contains("Where the installed Xsession"));
    }

    #[test]
    fn alpine_rdp_manual_explains_guarded_session_handoff_only_for_listed_releases() {
        let mut report = profile("alpine", "apk", InitSystem::OpenRc);
        report.os_version = Some("3.24.4".into());
        let guide = instructions(&report, DesktopProtocol::Rdp, 3389).unwrap();
        assert!(guide.note.contains("chooses only the confirmed file"));
        assert!(guide
            .verify
            .iter()
            .any(|command| command.contains("xinitrc")));

        report.os_version = Some("3.23.8".into());
        let guide = instructions(&report, DesktopProtocol::Rdp, 3389).unwrap();
        assert!(!guide.note.contains("chooses only the confirmed file"));
    }

    #[test]
    fn alpine_uninstall_manual_is_scoped_to_installed_component_packages() {
        let mut report = profile("alpine", "apk", InitSystem::OpenRc);
        report.os_version = Some("3.24.4".into());
        report.package_scan_complete = Some(true);
        report.installed_packages = vec![super::super::model::InstalledPackage {
            name: "xrdp-openrc".into(),
            version: "0.10.4-r0".into(),
        }];

        let guide = instructions(&report, DesktopProtocol::Rdp, 3389).unwrap();
        assert_eq!(
            guide.uninstall,
            [
                "sudo rc-service xrdp status",
                "sudo rc-service xrdp stop",
                "sudo rc-update del xrdp",
                "sudo apk --no-network --simulate del xrdp-openrc",
                "sudo apk --no-network del xrdp-openrc"
            ]
        );
        report.package_scan_complete = Some(false);
        assert!(instructions(&report, DesktopProtocol::Rdp, 3389)
            .unwrap()
            .uninstall
            .is_empty());
    }

    #[test]
    fn suse_rdp_manual_explains_the_checked_xsession_handoff() {
        for (id, version) in [("opensuse-leap", "16.1"), ("opensuse-tumbleweed", "2026")] {
            let mut report = profile(id, "zypper", InitSystem::Systemd);
            report.os_version = Some(version.into());
            let guide = instructions(&report, DesktopProtocol::Rdp, 3389).unwrap();
            assert!(guide.note.contains("~/.xsession"));
            assert!(guide.note.contains("installed scripts confirm"));
            assert!(guide
                .verify
                .iter()
                .any(|command| command.contains("/usr/etc/X11/xdm/Xsession")));
        }
    }

    #[test]
    fn suse_vnc_manual_describes_release_specific_models_without_start_commands() {
        for (id, version) in [("opensuse-leap", "16.0"), ("opensuse-tumbleweed", "2026")] {
            let mut report = profile(id, "zypper", InitSystem::Systemd);
            report.os_version = Some(version.into());
            let guide = instructions(&report, DesktopProtocol::Vnc, 5901).unwrap();
            assert!(guide.start.is_empty());
            assert!(guide.note.contains("one-time sessions"));
            assert!(guide.note.contains("persistent sessions"));
            assert!(guide.note.contains("loopback"));
            assert!(guide
                .verify
                .iter()
                .any(|command| command.contains("systemctl cat xvnc.socket")));
        }
    }

    #[test]
    fn gives_verified_debian_family_commands_and_preserves_selected_vnc_port() {
        let vnc = instructions(
            &profile("ubuntu", "apt", InitSystem::Systemd),
            DesktopProtocol::Vnc,
            5901,
        )
        .unwrap();
        assert!(vnc
            .install
            .iter()
            .any(|command| command.contains("tigervnc-standalone-server")));
        assert!(vnc
            .start
            .iter()
            .any(|command| command.contains("-rfbport 5901")));
        assert!(vnc
            .start
            .iter()
            .any(|command| command.contains("-localhost yes")));
        let display_two = instructions(
            &profile("ubuntu", "apt", InitSystem::Systemd),
            DesktopProtocol::Vnc,
            5902,
        )
        .unwrap();
        assert!(display_two
            .start
            .iter()
            .any(|command| command.contains("vncserver :2")));

        let rdp = instructions(
            &profile("debian", "apt", InitSystem::Systemd),
            DesktopProtocol::Rdp,
            3389,
        )
        .unwrap();
        assert!(rdp
            .start
            .iter()
            .any(|command| command.contains("xrdp.service")));
        let custom_port = instructions(
            &profile("ubuntu", "apt", InitSystem::Systemd),
            DesktopProtocol::Rdp,
            3390,
        )
        .unwrap();
        assert!(custom_port
            .verify
            .iter()
            .any(|command| command.contains(":3390")));
    }

    #[test]
    fn selects_package_and_init_commands_for_the_detected_host() {
        let alpine = profile("alpine", "apk", InitSystem::OpenRc);
        let rdp = instructions(&alpine, DesktopProtocol::Rdp, 3389).unwrap();
        assert!(rdp.install[0].contains("--simulate add xrdp xrdp-openrc"));
        assert!(rdp.install[1].contains("add xrdp xrdp-openrc"));
        assert!(rdp
            .install
            .iter()
            .all(|command| command.contains("/v3.24/")));
        assert_eq!(rdp.start, ["sudo rc-service xrdp start"]);
        let vnc = instructions(&alpine, DesktopProtocol::Vnc, 5901).unwrap();
        assert!(vnc
            .start
            .iter()
            .any(|command| command == "vncserver :1 -localhost yes -geometry 1920x1080 -depth 24"));
        assert!(vnc.note.contains("do not run both methods for display :1"));
        assert!(vnc.note.contains("VNC_USER/VNC_GROUP to root"));
        assert!(vnc
            .note
            .contains("regular desktop user's name and primary group"));
        let arch = profile("arch", "pacman", InitSystem::Systemd);
        assert!(instructions(&arch, DesktopProtocol::Rdp, 3389)
            .unwrap()
            .install
            .is_empty());
        assert_eq!(
            instructions(&arch, DesktopProtocol::Vnc, 5901)
                .unwrap()
                .install,
            ["sudo pacman -S tigervnc", "sudo pacman -S --needed --noconfirm xclip"]
        );
    }

    #[test]
    fn leaves_unknown_distributions_manual_only() {
        let fedora = instructions(
            &profile("fedora", "apt", InitSystem::Systemd),
            DesktopProtocol::Rdp,
            3389,
        )
        .unwrap();
        assert!(fedora.install.is_empty());
        assert!(fedora.note.contains("fedora"));
        let unknown = instructions(
            &ServiceInventoryReport::default(),
            DesktopProtocol::Vnc,
            5901,
        )
        .unwrap();
        assert!(unknown.install.is_empty());
        assert!(unknown.note.contains("unknown"));
        assert!(instructions(
            &profile("ubuntu", "apt", InitSystem::Systemd),
            DesktopProtocol::Vnc,
            0
        )
        .is_none());
    }

    #[test]
    fn gentoo_manual_guide_uses_its_registry_recipe_note() {
        let guide = instructions(
            &profile("gentoo", "emerge", InitSystem::Systemd),
            DesktopProtocol::Vnc,
            5901,
        )
        .unwrap();
        assert!(guide.note.contains("Portage"));
        assert!(guide.note.contains("TigerVNC USE flags"));
        assert!(guide.note.contains("Manual only"));
    }

    #[test]
    fn derives_manual_package_hints_from_id_like_without_enabling_automation() {
        let mut mint = profile("linuxmint", "apt", InitSystem::Systemd);
        mint.os_like = Some("ubuntu debian".into());
        let manual = instructions(&mint, DesktopProtocol::Rdp, 3389).unwrap();
        assert!(manual
            .install
            .iter()
            .any(|command| command.contains("xrdp")));
        assert!(manual.note.contains("ID_LIKE"));
        let vnc = instructions(&mint, DesktopProtocol::Vnc, 5901).unwrap();
        assert!(vnc
            .install
            .iter()
            .any(|command| command.contains("tigervnc-standalone-server")));
        assert!(vnc.note.contains("ID_LIKE"));
        assert!(super::super::plan::build_plan(
            &mint,
            DesktopProtocol::Rdp,
            super::super::plan::Intent::InstallAndStart
        )
        .is_err());
    }
}
