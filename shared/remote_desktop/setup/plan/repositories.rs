fn install_epel_release(report: &ServiceInventoryReport) -> Result<ActionPlan, &'static str> {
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
    Ok(ActionPlan {
        summary: "Install the EPEL release package",
        steps,
        warnings: vec!["Experimental. Confirm the configured package source is the distribution's official signed repository.".into()],
    })
}

fn enable_builder_repository(report: &ServiceInventoryReport) -> Result<ActionPlan, &'static str> {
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
    Ok(ActionPlan {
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
    })
}
