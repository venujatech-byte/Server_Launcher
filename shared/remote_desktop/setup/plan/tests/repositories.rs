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
