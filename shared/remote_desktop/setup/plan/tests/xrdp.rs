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
