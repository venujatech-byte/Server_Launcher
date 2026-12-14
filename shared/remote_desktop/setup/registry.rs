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

include!("registry/reference.rs");
include!("registry/packages.rs");
include!("registry/parse.rs");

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

include!("registry/tests.rs");
