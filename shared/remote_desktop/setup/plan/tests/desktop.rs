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
