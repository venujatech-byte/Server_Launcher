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
