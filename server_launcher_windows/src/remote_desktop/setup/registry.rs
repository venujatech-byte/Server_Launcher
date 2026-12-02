use super::model::ServiceInventoryReport;
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::OnceLock;

pub(super) const ALPINE_APK_PREFIX: &str = "apk --no-cache --repositories-file /dev/null --repository https://dl-cdn.alpinelinux.org/alpine/v3.24/main --repository https://dl-cdn.alpinelinux.org/alpine/v3.24/community";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    schema_version: u32,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Family {
    Debian,
    Rhel,
    Fedora,
    Suse,
    Arch,
    Alpine,
    Gentoo,
    Windows,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    id: String,
    family: Family,
    name: String,
    manual_note: String,
    priority: u8,
    rdp_difficulty: String,
    vnc_difficulty: String,
    rdp_service: String,
    vnc_service: String,
    rdp_audio: String,
    rdp_support: String,
    vnc_support: String,
    xfce_package: Option<String>,
    rdp_package: Option<String>,
    rdp_install_packages: Option<String>,
    #[serde(default)]
    rdp_optional_packages: Vec<String>,
    vnc_package: Option<String>,
    rdp_yum_package: Option<String>,
    #[serde(default)]
    apt_rdp_packages: Vec<String>,
    #[serde(default)]
    apt_vnc_packages: Vec<String>,
    #[serde(default)]
    apk_rdp_packages: Vec<String>,
    #[serde(default)]
    apk_vnc_packages: Vec<String>,
    #[serde(default)]
    releases: Vec<String>,
    #[serde(default)]
    majors: Vec<String>,
    #[serde(default)]
    rolling: bool,
    name_contains: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::remote_desktop) enum Release {
    Listed,
    Unsupported,
    Unknown,
}

fn registry() -> Option<&'static Registry> {
    static REGISTRY: OnceLock<Option<Registry>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| parse_registry(include_str!("installer_registry.json")))
        .as_ref()
}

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

pub(super) fn xfce_package(report: &ServiceInventoryReport) -> Option<&'static str> {
    if resolve(report) != Release::Listed {
        return None;
    }
    let id = report.os_id.as_deref()?;
    let manager = report.package_manager.as_deref()?;
    registry()?
        .targets
        .iter()
        .find(|target| {
            target.id == id
                && match (&target.family, manager) {
                    (Family::Debian, "apt") | (Family::Alpine, "apk") | (Family::Arch, "pacman") => true,
                    (Family::Suse, "zypper") => id == "opensuse-tumbleweed" || (id == "opensuse-leap" && report.os_version.as_deref() == Some("16.0")),
                    _ => false,
                }
        })?
        .xfce_package
        .as_deref()
}

pub(super) fn linux_packages(
    report: &ServiceInventoryReport,
) -> Option<(Option<&'static str>, &'static str)> {
    if resolve(report) != Release::Listed {
        return None;
    }
    let id = report.os_id.as_deref()?;
    let manager = report.package_manager.as_deref()?;
    let target = registry()?.targets.iter().find(|target| {
        target.id == id
            && match (&target.family, manager) {
                (Family::Debian, "apt")
                | (Family::Rhel, "dnf" | "yum")
                | (Family::Fedora, "dnf")
                | (Family::Suse, "zypper")
                | (Family::Arch, "pacman")
                | (Family::Alpine, "apk") => true,
                _ => false,
            }
    })?;
    let rdp_package = if manager == "yum" && matches!(&target.family, Family::Rhel) {
        target.rdp_yum_package.as_deref()
    } else {
        target.rdp_package.as_deref()
    };
    Some((rdp_package, target.vnc_package.as_deref()?))
}

pub(super) fn rpm_rdp_packages(report: &ServiceInventoryReport) -> Option<&'static str> {
    if resolve(report) != Release::Listed
        || !matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
    {
        return None;
    }
    registry()?
        .targets
        .iter()
        .find(|target| {
            target.id == report.os_id.as_deref().unwrap_or_default()
                && matches!(target.family, Family::Rhel | Family::Fedora)
        })?
        .rdp_install_packages
        .as_deref()
}

pub(super) fn rpm_rdp_install_packages(report: &ServiceInventoryReport) -> Option<String> {
    rpm_rdp_packages(report)?;
    let id = report.os_id.as_deref()?;
    let target = registry()?
        .targets
        .iter()
        .find(|target| target.id == id)?;
    if report.rpm_rdp_package_query_complete != Some(true) {
        return None;
    }
    let available = &report.rpm_rdp_available_packages;
    let packages = target.rdp_install_packages.as_deref()?;
    let selected = packages
        .split_ascii_whitespace()
        .filter(|package| available.iter().any(|candidate| candidate == package))
        .collect::<Vec<_>>();
    if selected.first().copied() != target.rdp_package.as_deref()
        || target
            .rdp_install_packages
            .as_deref()?
            .split_ascii_whitespace()
            .any(|package| {
                !target.rdp_optional_packages.iter().any(|optional| optional == package)
                    && !available.iter().any(|candidate| candidate == package)
            })
    {
        return None;
    }
    Some(selected.join(" "))
}

pub(super) fn rpm_vnc_install_package(report: &ServiceInventoryReport) -> Option<&'static str> {
    if resolve(report) != Release::Listed
        || !matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))
        || report.rpm_vnc_package_query_complete != Some(true)
    {
        return None;
    }
    let package = linux_packages(report)?.1;
    report
        .rpm_vnc_available_packages
        .iter()
        .any(|available| available == package)
        .then_some(package)
}

pub(super) fn manual_note(report: &ServiceInventoryReport) -> Option<&'static str> {
    if resolve(report) != Release::Listed {
        return None;
    }
    let id = report.os_id.as_deref()?;
    registry()?
        .targets
        .iter()
        .find(|target| target.id == id)
        .map(|target| target.manual_note.as_str())
}

pub(in crate::remote_desktop) fn protocol_manual_only(
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> bool {
    use super::super::credentials::DesktopProtocol;

    if resolve(report) != Release::Listed {
        return false;
    }
    let Some(id) = report.os_id.as_deref() else {
        return false;
    };
    registry()
        .and_then(|registry| registry.targets.iter().find(|target| target.id == id))
        .is_some_and(|target| {
            let support = match protocol {
                DesktopProtocol::Rdp => &target.rdp_support,
                DesktopProtocol::Vnc => &target.vnc_support,
            };
            support == "Manual only"
        })
}

pub(super) fn apt_server_packages(
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> Option<&'static [String]> {
    use super::super::credentials::DesktopProtocol;
    if report.package_manager.as_deref() != Some("apt") || resolve(report) != Release::Listed {
        return None;
    }
    let registry = registry()?;
    let id = report.os_id.as_deref()?;
    let target = registry
        .targets
        .iter()
        .find(|target| target.id == id && matches!(target.family, Family::Debian))?;
    let packages = match protocol {
        DesktopProtocol::Rdp => &target.apt_rdp_packages,
        DesktopProtocol::Vnc => &target.apt_vnc_packages,
    };
    (!packages.is_empty()).then_some(packages)
}

pub(in crate::remote_desktop) fn status_packages(
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> Vec<&'static str> {
    use super::super::credentials::DesktopProtocol;
    if let Some(packages) = apt_server_packages(report, protocol)
        .or_else(|| apk_server_packages(report, protocol))
    {
        return packages.iter().map(String::as_str).collect();
    }
    if protocol == DesktopProtocol::Rdp {
        if let Some(packages) = rpm_rdp_packages(report) {
            return packages.split_ascii_whitespace().collect();
        }
    }
    let Some((rdp, vnc)) = linux_packages(report) else {
        return Vec::new();
    };
    match protocol {
        DesktopProtocol::Rdp => rdp.into_iter().collect(),
        DesktopProtocol::Vnc => vec![vnc],
    }
}

pub(super) fn apk_server_packages(
    report: &ServiceInventoryReport,
    protocol: super::super::credentials::DesktopProtocol,
) -> Option<&'static [String]> {
    use super::super::credentials::DesktopProtocol;
    if report.package_manager.as_deref() != Some("apk") || resolve(report) != Release::Listed {
        return None;
    }
    let target = registry()?.targets.iter().find(|target| {
        target.id == report.os_id.as_deref().unwrap_or_default()
            && matches!(target.family, Family::Alpine)
    })?;
    let packages = match protocol {
        DesktopProtocol::Rdp => &target.apk_rdp_packages,
        DesktopProtocol::Vnc => &target.apk_vnc_packages,
    };
    (!packages.is_empty()).then_some(packages)
}

fn parse_registry(input: &str) -> Option<Registry> {
    let registry: Registry = serde_json::from_str(input).ok()?;
    if registry.schema_version != 6 || registry.targets.is_empty() {
        return None;
    }
    let mut ids = HashSet::new();
    let mut windows_builds = HashSet::new();
    for target in &registry.targets {
        let is_apt_target =
            !target.apt_rdp_packages.is_empty() || !target.apt_vnc_packages.is_empty();
        let is_apk_target =
            !target.apk_rdp_packages.is_empty() || !target.apk_vnc_packages.is_empty();
        let is_rpm_rdp_target = matches!(target.family, Family::Rhel | Family::Fedora)
            && target.rdp_support != "Manual only";
        if (is_apt_target && !matches!(target.family, Family::Debian))
            || (is_apk_target && !matches!(target.family, Family::Alpine))
            || (matches!(target.family, Family::Debian)
                && ((target.rdp_support != "Manual only" && target.apt_rdp_packages.is_empty())
                    || (target.vnc_support != "Manual only" && target.apt_vnc_packages.is_empty())))
            || (is_apt_target
                && (target.apt_rdp_packages.first().map(String::as_str)
                    != target.rdp_package.as_deref()
                    || target.apt_vnc_packages.first().map(String::as_str)
                        != target.vnc_package.as_deref()
                    || target.apt_rdp_packages.is_empty()
                    || target.apt_vnc_packages.is_empty()))
            || [&target.apt_rdp_packages, &target.apt_vnc_packages]
                .into_iter()
                .flatten()
                .any(|package| {
                    !package.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                        || !package.bytes().all(|byte| {
                            byte.is_ascii_lowercase()
                                || byte.is_ascii_digit()
                                || b".-".contains(&byte)
                        })
                })
            || (is_rpm_rdp_target
                && target
                    .rdp_install_packages
                    .as_deref()
                    .map_or(true, |packages| {
                        packages.split_ascii_whitespace().next()
                            != target.rdp_package.as_deref()
                    }))
            || (is_rpm_rdp_target
                && !target
                    .rdp_optional_packages
                    .iter()
                    .any(|package| package == "xrdp-selinux"))
            || target.rdp_install_packages.as_deref().is_some_and(|packages| {
                !matches!(target.family, Family::Rhel | Family::Fedora)
                    || packages.split_ascii_whitespace().any(|package| {
                        package.is_empty()
                            || !package
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || b"+._-".contains(&byte))
                    })
            })
            || (matches!(target.family, Family::Alpine)
                && ((target.rdp_support != "Manual only" && target.apk_rdp_packages.is_empty())
                    || (target.vnc_support != "Manual only" && target.apk_vnc_packages.is_empty())))
            || (is_apk_target
                && (target.apk_rdp_packages.first().map(String::as_str)
                    != target.rdp_package.as_deref()
                    || target.apk_vnc_packages.first().map(String::as_str)
                        != target.vnc_package.as_deref()))
            || [&target.apk_rdp_packages, &target.apk_vnc_packages]
                .into_iter()
                .flatten()
                .any(|package| {
                    !package.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                        || !package.bytes().all(|byte| {
                            byte.is_ascii_lowercase()
                                || byte.is_ascii_digit()
                                || b".-".contains(&byte)
                        })
                })
            || target.rdp_optional_packages.iter().any(|optional| {
                !target.rdp_install_packages.as_deref().is_some_and(|packages| {
                    packages.split_ascii_whitespace().any(|package| package == optional)
                }) || !optional
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+._-".contains(&byte))
            })
            || (target.rdp_yum_package.is_some() && !matches!(target.family, Family::Rhel))
            || (!matches!(target.family, Family::Windows)
                && target.rdp_support != "Manual only"
                && target.rdp_package.is_none())
            || (!matches!(target.family, Family::Windows)
                && target.vnc_support != "Manual only"
                && target.vnc_package.is_none())
            || [&target.rdp_package, &target.vnc_package]
                .into_iter()
                .flatten()
                .any(|package| {
                    package.is_empty()
                        || !package
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"+._-".contains(&byte))
                })
            || target.rdp_yum_package.as_deref().is_some_and(|package| {
                package.is_empty()
                    || !package
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"+._-".contains(&byte))
            })
            || target.xfce_package.as_deref().is_some_and(|package| {
                !matches!(
                    (&target.family, package),
                    (Family::Debian, "xfce4" | "kali-desktop-xfce") | (Family::Alpine | Family::Arch, "xfce4") | (Family::Suse, "xfce")
                )
            })
            || target.name.trim().is_empty()
            || target.manual_note.trim().is_empty()
            || !(1..=14).contains(&target.priority)
            || !["Easy", "Medium", "Hard", "Very hard"].contains(&target.rdp_difficulty.as_str())
            || !["Easy", "Medium", "Hard", "Very hard"].contains(&target.vnc_difficulty.as_str())
            || target.rdp_service.trim().is_empty()
            || target.vnc_service.trim().is_empty()
            || target.rdp_audio.trim().is_empty()
            || !["Experimental", "Manual only"].contains(&target.rdp_support.as_str())
            || !["Experimental", "Manual only"].contains(&target.vnc_support.as_str())
            || target.id.is_empty()
            || !(target
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
            || target
                .name_contains
                .as_ref()
                .is_some_and(|name| name.trim().is_empty())
            || usize::from(target.rolling)
                + usize::from(!target.releases.is_empty())
                + usize::from(!target.majors.is_empty())
                != 1
        {
            return None;
        }
        let mut versions = HashSet::new();
        if !target.releases.iter().chain(&target.majors).all(|version| {
            version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                && versions.insert(version)
        }) || (!target.majors.is_empty()
            && (!matches!(target.family, Family::Rhel)
                || target.majors.iter().any(|major| major.contains('.'))))
        {
            return None;
        }
        if target.id == "windows" {
            if !matches!(target.family, Family::Windows)
                || target.name_contains.is_none()
                || target.releases.is_empty()
                || !target
                    .releases
                    .iter()
                    .all(|build| {
                        windows_builds.insert((
                            build.clone(),
                            target.name_contains.as_deref().unwrap_or_default().to_owned(),
                        ))
                    })
            {
                return None;
            }
        } else if matches!(target.family, Family::Windows) || !ids.insert(&target.id) {
            return None;
        }
    }
    Some(registry)
}

pub(in crate::remote_desktop) fn resolve(report: &ServiceInventoryReport) -> Release {
    let Some(id) = report.os_id.as_deref() else {
        return Release::Unknown;
    };
    let Some(registry) = registry() else {
        return Release::Unknown;
    };
    for target in registry.targets.iter().filter(|target| target.id == id) {
        if target.name_contains.as_ref().is_some_and(|name| {
            !report
                .os_pretty_name
                .as_deref()
                .is_some_and(|pretty| pretty.contains(name))
        }) {
            continue;
        }
        if target.rolling {
            return Release::Listed;
        }
        let Some(version) = report.os_version.as_deref() else {
            continue;
        };
        let listed = target.releases.iter().any(|release| {
            release == version
                || matches!(target.family, Family::Alpine)
                    && version
                        .strip_prefix(release.as_str())
                        .and_then(|suffix| suffix.strip_prefix('.'))
                        .is_some_and(|patch| {
                            !patch.is_empty() && patch.bytes().all(|byte| byte.is_ascii_digit())
                        })
        });
        let listed_major = matches!(target.family, Family::Rhel)
            && version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            && version
                .split('.')
                .next()
                .is_some_and(|major| target.majors.iter().any(|candidate| candidate == major));
        if listed || listed_major {
            return Release::Listed;
        }
    }
    Release::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_rejects_duplicate_targets_and_mixed_version_rules() {
        assert!(registry().is_some());
        let fields = r#""priority":1,"rdp_difficulty":"Easy","vnc_difficulty":"Easy","rdp_service":"rdp","vnc_service":"vnc","rdp_audio":"unknown","rdp_support":"Experimental","vnc_support":"Experimental","rdp_package":"xrdp","vnc_package":"tigervnc""#;
        for targets in [
            format!(r#"{{"id":"arch","family":"arch","name":"Fixture","manual_note":"Fixture","rolling":true,"releases":["1"],{fields}}}"#),
            format!(r#"{{"id":"ubuntu","family":"debian","name":"Fixture","manual_note":"Fixture","releases":["24.04"],{fields}}},{{"id":"ubuntu","family":"debian","name":"Fixture","manual_note":"Fixture","releases":["26.04"],{fields}}}"#),
            format!(r#"{{"id":"windows","family":"windows","name":"Fixture","name_contains":"Windows Server","manual_note":"Fixture","releases":["26100"],{fields}}}"#),
            format!(r#"{{"id":"windows","family":"windows","name":"Fixture","name_contains":"Windows Server","manual_note":"Fixture","releases":["26100"],{fields}}},{{"id":"windows","family":"windows","name":"Duplicate","name_contains":"Windows Server","manual_note":"Fixture","releases":["26100"],{fields}}}"#),
        ] {
            assert!(
                parse_registry(&format!(r#"{{"schema_version":6,"targets":[{targets}]}}"#))
                    .is_none()
            );
        }
        for field in ["rdp_package", "vnc_package"] {
            let registry = include_str!("installer_registry.json").replace(
                &format!(r#""{field}":"{}""#, if field == "rdp_package" { "xrdp" } else { "tigervnc-standalone-server" }),
                &format!(r#""{field}":null"#),
            );
            assert!(parse_registry(&registry).is_none(), "{field}");
        }
    }

    fn release(id: &str, version: &str, name: &str) -> Release {
        resolve(&ServiceInventoryReport {
            os_id: Some(id.into()),
            os_version: Some(version.into()),
            os_pretty_name: Some(name.into()),
            ..Default::default()
        })
    }

    #[test]
    fn matches_pinned_releases_and_alpine_patch_versions() {
        for (id, listed, unlisted) in [
            ("fedora", "45", "46"),
            ("opensuse-leap", "16.1", "16.2"),
            ("alpine", "3.24.4", "3.24.4_rc1"),
            ("windows", "26300", "26000"),
        ] {
            assert_eq!(
                release(id, listed, "Windows (Professional)"),
                Release::Listed
            );
            assert_eq!(
                release(id, unlisted, "Windows (Professional)"),
                Release::Unsupported
            );
        }
    }

    #[test]
    fn listed_linux_package_names_come_from_the_registry() {
        use super::super::model::InitSystem;

        let fixtures = [
            (
                "ubuntu",
                Some("24.04"),
                "apt",
                "Ubuntu",
                Some("xrdp"),
                "tigervnc-standalone-server",
            ),
            (
                "debian",
                Some("13"),
                "apt",
                "Debian",
                Some("xrdp"),
                "tigervnc-standalone-server",
            ),
            (
                "fedora",
                Some("45"),
                "dnf",
                "Fedora",
                Some("xrdp"),
                "tigervnc-x11-server",
            ),
            (
                "opensuse-leap",
                Some("16.0"),
                "zypper",
                "openSUSE Leap",
                Some("xrdp"),
                "xorg-x11-Xvnc",
            ),
            ("arch", None, "pacman", "Arch Linux", None, "tigervnc"),
            (
                "alpine",
                Some("3.24.4"),
                "apk",
                "Alpine Linux",
                Some("xrdp"),
                "tigervnc",
            ),
            (
                "ol",
                Some("8.10"),
                "yum",
                "Oracle Linux",
                None,
                "tigervnc-server",
            ),
        ];
        for (id, version, manager, pretty, expected_rdp, expected_vnc) in fixtures {
            let report = ServiceInventoryReport {
                os_id: Some(id.into()),
                os_version: version.map(str::to_owned),
                os_pretty_name: Some(pretty.into()),
                package_manager: Some(manager.into()),
                init_system: Some(InitSystem::Systemd),
                ..Default::default()
            };
            assert_eq!(
                linux_packages(&report),
                Some((expected_rdp, expected_vnc)),
                "{id}"
            );
        }

        let mut unsupported = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            os_version: Some("24.10".into()),
            package_manager: Some("apt".into()),
            ..Default::default()
        };
        assert_eq!(linux_packages(&unsupported), None);
        unsupported.os_version = Some("24.04".into());
        unsupported.package_manager = Some("dnf".into());
        assert_eq!(linux_packages(&unsupported), None);
    }

    #[test]
    fn alpine_package_sets_are_exact_release_and_package_manager_bound() {
        use super::super::super::credentials::DesktopProtocol::{Rdp, Vnc};

        let mut report = ServiceInventoryReport {
            os_id: Some("alpine".into()),
            os_version: Some("3.24.4".into()),
            package_manager: Some("apk".into()),
            ..Default::default()
        };
        assert_eq!(apk_server_packages(&report, Rdp).unwrap(), ["xrdp", "xrdp-openrc"]);
        assert_eq!(apk_server_packages(&report, Vnc).unwrap(), ["tigervnc", "tigervnc-openrc"]);
        report.package_manager = Some("apt".into());
        assert!(apk_server_packages(&report, Rdp).is_none());
        report.package_manager = Some("apk".into());
        report.os_version = Some("3.25.0".into());
        assert!(apk_server_packages(&report, Rdp).is_none());
    }

    #[test]
    fn apt_component_packages_are_owned_and_validated_per_target() {
        use super::super::super::credentials::DesktopProtocol;

        let report = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            os_version: Some("24.04".into()),
            package_manager: Some("apt".into()),
            ..Default::default()
        };
        assert_eq!(
            apt_server_packages(&report, DesktopProtocol::Rdp).unwrap(),
            ["xrdp", "xorgxrdp", "dbus-x11"]
        );
        assert_eq!(
            apt_server_packages(&report, DesktopProtocol::Vnc).unwrap(),
            ["tigervnc-standalone-server", "tigervnc-tools", "dbus-x11", "pulseaudio-utils"]
        );

        let invalid = include_str!("installer_registry.json")
            .replace("\"apt_rdp_packages\":[\"xrdp\",", "\"apt_rdp_packages\":[\"xrdp;id\",");
        assert!(parse_registry(&invalid).is_none());
        let missing = include_str!("installer_registry.json")
            .replace("\"apt_rdp_packages\":[\"xrdp\",\"xorgxrdp\",\"dbus-x11\"],", "");
        assert!(parse_registry(&missing).is_none());
    }

    #[test]
    fn rpm_xrdp_package_sets_are_selected_from_the_target_registry_entry() {
        for (id, version, name, manager) in [
            ("fedora", "45", "Fedora", "dnf"),
            ("almalinux", "9", "AlmaLinux", "dnf"),
            ("rocky", "8", "Rocky Linux", "yum"),
            ("ol", "9", "Oracle Linux", "dnf"),
        ] {
            let report = ServiceInventoryReport {
                os_id: Some(id.into()),
                os_version: Some(version.into()),
                os_pretty_name: Some(name.into()),
                package_manager: Some(manager.into()),
                ..Default::default()
            };
            assert_eq!(
                rpm_rdp_packages(&report),
                Some("xrdp xorgxrdp xrdp-selinux"),
                "{id}"
            );
        }

        let manual = ServiceInventoryReport {
            os_id: Some("amzn".into()),
            os_version: Some("2023".into()),
            package_manager: Some("dnf".into()),
            ..Default::default()
        };
        assert_eq!(rpm_rdp_packages(&manual), None);
    }

    #[test]
    fn rpm_install_uses_only_packages_confirmed_by_the_cache_query() {
        let mut report = ServiceInventoryReport {
            os_id: Some("fedora".into()),
            os_version: Some("45".into()),
            os_pretty_name: Some("Fedora".into()),
            package_manager: Some("dnf".into()),
            rpm_rdp_package_query_complete: Some(true),
            rpm_rdp_available_packages: vec![
                "xrdp".into(),
                "xorgxrdp".into(),
                "xrdp-selinux".into(),
            ],
            ..Default::default()
        };
        assert_eq!(
            rpm_rdp_install_packages(&report).as_deref(),
            Some("xrdp xorgxrdp xrdp-selinux")
        );

        report.rpm_rdp_available_packages.pop();
        assert_eq!(
            rpm_rdp_install_packages(&report).as_deref(),
            Some("xrdp xorgxrdp")
        );
        report.rpm_rdp_available_packages.pop();
        assert_eq!(rpm_rdp_install_packages(&report), None);
        report.rpm_rdp_package_query_complete = None;
        assert_eq!(rpm_rdp_install_packages(&report), None);
    }

    #[test]
    fn rpm_vnc_install_requires_the_registry_package_in_the_cache_query() {
        let mut report = ServiceInventoryReport {
            os_id: Some("fedora".into()),
            os_version: Some("45".into()),
            package_manager: Some("dnf".into()),
            rpm_vnc_package_query_complete: Some(true),
            rpm_vnc_available_packages: vec!["tigervnc-server".into()],
            ..Default::default()
        };
        assert_eq!(rpm_vnc_install_package(&report), None);
        report.rpm_vnc_available_packages.push("tigervnc-x11-server".into());
        assert_eq!(rpm_vnc_install_package(&report), Some("tigervnc-x11-server"));
        report.rpm_vnc_package_query_complete = None;
        assert_eq!(rpm_vnc_install_package(&report), None);
    }

    #[test]
    fn gentoo_registry_keeps_its_manual_recipe_note() {
        let report = ServiceInventoryReport {
            os_id: Some("gentoo".into()),
            package_manager: Some("emerge".into()),
            ..Default::default()
        };
        let note = manual_note(&report).unwrap();
        assert!(note.contains("Portage"));
        assert!(note.contains("TigerVNC USE flags"));
    }

    #[test]
    fn registry_rejects_unsafe_package_names() {
        let input = include_str!("installer_registry.json")
            .replace("\"vnc_package\":\"tigervnc\"", "\"vnc_package\":\"tigervnc;id\"");
        assert!(parse_registry(&input).is_none());
        let input = include_str!("installer_registry.json").replace(
            "\"rdp_install_packages\":\"xrdp xorgxrdp xrdp-selinux\"",
            "\"rdp_install_packages\":\"xrdp;id\"",
        );
        assert!(parse_registry(&input).is_none());
        let input = include_str!("installer_registry.json")
            .replace(",\"rdp_install_packages\":\"xrdp xorgxrdp xrdp-selinux\"", "");
        assert!(parse_registry(&input).is_none());
        let input = include_str!("installer_registry.json")
            .replace(",\"rdp_optional_packages\":[\"xrdp-selinux\"]", "");
        assert!(parse_registry(&input).is_none());
    }

    #[test]
    fn registry_matches_explicit_release_boundaries() {
        assert_eq!(release("ubuntu", "24.04", ""), Release::Listed);
        assert_eq!(release("ubuntu", "24.10", ""), Release::Unsupported);
        assert_eq!(release("rocky", "9.6", ""), Release::Listed);
        assert_eq!(release("rocky", "10.0", ""), Release::Unsupported);
        assert_eq!(release("centos", "9", "CentOS Linux"), Release::Unsupported);
        assert_eq!(release("centos", "9", "CentOS Stream"), Release::Listed);
        assert_eq!(release("arch", "", ""), Release::Listed);
        assert_eq!(
            release("windows", "26100", "Windows Server (ServerStandard)"),
            Release::Listed
        );
        assert_eq!(
            release("windows", "26100", "Windows 11 Pro (Professional)"),
            Release::Listed
        );
        assert_eq!(
            release("windows", "26100", "Windows (Core)"),
            Release::Unsupported
        );
    }

    #[test]
    fn os_reference_entries_cover_every_registry_release_and_generate_both_guides() {
        use super::super::super::credentials::DesktopProtocol;

        let references = references();
        assert!(references.iter().any(|entry| entry.label == "Rocky Linux · 8"));
        assert!(references.iter().any(|entry| entry.label == "Rocky Linux · 9"));
        assert!(references.iter().any(|entry| entry.label == "Windows Server · 17763"));
        assert!(references.iter().any(|entry| entry.label == "Windows 11 Pro · 26200"));
        for entry in references {
            for protocol in [DesktopProtocol::Rdp, DesktopProtocol::Vnc] {
                assert!(
                    super::super::manual::instructions(
                        &entry.report,
                        protocol,
                        if protocol == DesktopProtocol::Rdp { 3389 } else { 5901 },
                    )
                    .is_some(),
                    "missing {protocol:?} guide for {}",
                    entry.label
                );
            }
        }
    }
}
