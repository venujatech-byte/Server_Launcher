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
            let registry = include_str!("../installer_registry.json").replace(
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

        let invalid = include_str!("../installer_registry.json")
            .replace("\"apt_rdp_packages\":[\"xrdp\",", "\"apt_rdp_packages\":[\"xrdp;id\",");
        assert!(parse_registry(&invalid).is_none());
        let missing = include_str!("../installer_registry.json")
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
        let input = include_str!("../installer_registry.json")
            .replace("\"vnc_package\":\"tigervnc\"", "\"vnc_package\":\"tigervnc;id\"");
        assert!(parse_registry(&input).is_none());
        let input = include_str!("../installer_registry.json").replace(
            "\"rdp_install_packages\":\"xrdp xorgxrdp xrdp-selinux\"",
            "\"rdp_install_packages\":\"xrdp;id\"",
        );
        assert!(parse_registry(&input).is_none());
        let input = include_str!("../installer_registry.json")
            .replace(",\"rdp_install_packages\":\"xrdp xorgxrdp xrdp-selinux\"", "");
        assert!(parse_registry(&input).is_none());
        let input = include_str!("../installer_registry.json")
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
