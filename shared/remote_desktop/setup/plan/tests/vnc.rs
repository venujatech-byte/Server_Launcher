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
