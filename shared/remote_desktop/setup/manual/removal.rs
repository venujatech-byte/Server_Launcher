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
