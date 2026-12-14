pub(crate) struct OsReference {
    pub label: String,
    pub release: String,
    pub note: String,
    pub priority: u8,
    pub rdp_difficulty: String,
    pub vnc_difficulty: String,
    pub rdp_service: String,
    pub vnc_service: String,
    pub rdp_audio: String,
    pub rdp_support: String,
    pub vnc_support: String,
    pub init: &'static str,
    pub report: ServiceInventoryReport,
}

pub(in crate::remote_desktop) fn references() -> &'static [OsReference] {
    static REFERENCES: OnceLock<Vec<OsReference>> = OnceLock::new();
    REFERENCES
        .get_or_init(|| {
            let mut references = Vec::new();
            for target in registry().into_iter().flat_map(|registry| &registry.targets) {
                let versions: Vec<&str> = if target.rolling {
                    vec!["Rolling"]
                } else if target.majors.is_empty() {
                    target.releases.iter().map(String::as_str).collect()
                } else {
                    target.majors.iter().map(String::as_str).collect()
                };
                for release in versions {
                    let mut report = ServiceInventoryReport {
                        os_id: Some(target.id.clone()),
                        os_version: (release != "Rolling").then(|| release.to_owned()),
                        os_pretty_name: Some(target.name_contains.as_ref().map_or_else(
                            || target.name.clone(),
                            |name| format!("{} {name}", target.name),
                        )),
                        package_manager: match &target.family {
                            Family::Debian => Some("apt"),
                            Family::Rhel | Family::Fedora => Some("dnf"),
                            Family::Suse => Some("zypper"),
                            Family::Arch => Some("pacman"),
                            Family::Alpine => Some("apk"),
                            Family::Gentoo => Some("emerge"),
                            Family::Windows => None,
                        }
                        .map(str::to_owned),
                        init_system: match &target.family {
                            Family::Alpine => Some(super::model::InitSystem::OpenRc),
                            Family::Windows => None,
                            _ => Some(super::model::InitSystem::Systemd),
                        },
                        ..Default::default()
                    };
                    if target.id == "ol" && report.os_version.as_deref() == Some("9") {
                        report.enabled_extra_repositories = Some("ol9_developer_EPEL".into());
                    }
                    references.push(OsReference {
                        label: format!("{} · {}", target.name, release),
                        release: release.to_owned(),
                        note: target.manual_note.clone(),
                        priority: target.priority,
                        rdp_difficulty: target.rdp_difficulty.clone(),
                        vnc_difficulty: target.vnc_difficulty.clone(),
                        rdp_service: target.rdp_service.clone(),
                        vnc_service: target.vnc_service.clone(),
                        rdp_audio: target.rdp_audio.clone(),
                        rdp_support: target.rdp_support.clone(),
                        vnc_support: target.vnc_support.clone(),
                        init: match &target.family {
                            Family::Alpine => "OpenRC",
                            Family::Windows => "Windows SCM",
                            Family::Gentoo => "OpenRC / systemd",
                            _ => "systemd",
                        },
                        report,
                    });
                }
            }
            references
        })
        .as_slice()
}
