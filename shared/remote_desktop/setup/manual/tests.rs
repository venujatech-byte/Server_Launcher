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
