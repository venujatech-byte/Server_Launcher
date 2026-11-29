use super::model::ServiceInventoryReport;
use serde::Deserialize;
use std::sync::OnceLock;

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
    #[serde(default)]
    releases: Vec<String>,
    #[serde(default)]
    majors: Vec<String>,
    #[serde(default)]
    rolling: bool,
    name_contains: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Release {
    Listed,
    Unsupported,
    Unknown,
}

fn registry() -> Option<&'static Registry> {
    static REGISTRY: OnceLock<Option<Registry>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            let registry: Registry =
                serde_json::from_str(include_str!("installer_registry.json")).ok()?;
            (registry.schema_version == 1).then_some(registry)
        })
        .as_ref()
}

pub(super) fn resolve(report: &ServiceInventoryReport) -> Release {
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
        let listed = target.releases.iter().any(|release| release == version);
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

    fn release(id: &str, version: &str, name: &str) -> Release {
        resolve(&ServiceInventoryReport {
            os_id: Some(id.into()),
            os_version: Some(version.into()),
            os_pretty_name: Some(name.into()),
            ..Default::default()
        })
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
            release("windows", "26100", "Windows (Core)"),
            Release::Unsupported
        );
    }
}
