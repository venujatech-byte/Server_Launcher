#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_allowlisted_install_targets_are_owned() {
        assert_eq!(
            requested_packages("sudo apt-get install -y xrdp xorgxrdp"),
            vec!["xrdp", "xorgxrdp"]
        );
        assert_eq!(
            requested_packages("sudo dnf -y install xrdp xorgxrdp"),
            vec!["xrdp", "xorgxrdp"]
        );
        assert_eq!(
            requested_packages("sudo apt-get install -y xfce4 dbus-x11"),
            vec!["xfce4", "dbus-x11"]
        );
        assert_eq!(
            requested_packages("sudo apt-get install -y pipewire-module-xrdp"),
            vec!["pipewire-module-xrdp"]
        );
        assert_eq!(
            requested_packages("sudo dnf -y install pulseaudio-module-xrdp"),
            vec!["pulseaudio-module-xrdp"]
        );
        assert_eq!(
            requested_packages("sudo apk add xrdp xrdp-openrc"),
            vec!["xrdp", "xrdp-openrc"]
        );
        assert_eq!(
            requested_packages("sudo pacman -S --needed extra/xfce4"),
            vec!["xfce4"]
        );
        assert_eq!(
            requested_packages("sudo apt-get remove -y xrdp"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn component_removal_includes_only_owned_installed_non_shared_companions() {
        let candidates = vec!["xrdp".into(), "xorgxrdp".into(), "dbus-x11".into()];
        let owned = vec![
            InstalledPackage { name: "xorgxrdp".into(), version: "1".into() },
            InstalledPackage { name: "dbus-x11".into(), version: "1".into() },
        ];
        let installed = owned.clone();
        assert_eq!(
            select_owned_companions(&candidates, Some("xrdp"), &owned, &installed),
            ["xorgxrdp"]
        );
        assert!(select_owned_companions(&candidates, Some("xrdp"), &owned, &[]).is_empty());
    }

    #[test]
    fn apk_ownership_tracks_only_new_packages_for_the_installing_component() {
        let candidates = vec!["xrdp".into()];
        let components = vec![
            ComponentPackages {
                component: "rdp".into(),
                packages: vec![
                    InstalledPackage { name: "xrdp".into(), version: "1".into() },
                    InstalledPackage { name: "libx11".into(), version: "1".into() },
                    InstalledPackage { name: "rdp-dependency".into(), version: "1".into() },
                ],
            },
            ComponentPackages {
                component: "desktop".into(),
                packages: vec![
                    InstalledPackage { name: "libx11".into(), version: "1".into() },
                ],
            },
        ];
        let mut candidates = candidates;
        append_apk_component_candidates(&mut candidates, &components, "rdp");
        assert_eq!(candidates, ["xrdp", "rdp-dependency"]);
        assert_eq!(
            new_packages(
                &[InstalledPackage { name: "base".into(), version: "1".into() }],
                &[
                    InstalledPackage { name: "base".into(), version: "1".into() },
                    InstalledPackage { name: "xrdp".into(), version: "1".into() },
                    InstalledPackage { name: "libx11".into(), version: "1".into() },
                ],
                &["xrdp".into()],
                true,
            )
            .iter()
            .map(|package| package.name.as_str())
            .collect::<Vec<_>>(),
            ["xrdp", "libx11"]
        );
    }

    #[test]
    fn older_ownership_records_default_to_no_component_scopes() {
        let file: OwnershipFile = serde_json::from_str(
            r#"{"version":1,"hosts":[{"host_id":"id","host":"host","ssh_port":22,"ssh_user":"user","os_id":"alpine","os_version":"3.24","packages":[]}]}"#,
        )
        .unwrap();
        assert!(file.hosts[0].components.is_empty());
    }

    #[test]
    fn verified_component_removal_drops_its_scope_but_keeps_other_owners() {
        let mut components = vec![
            ComponentPackages {
                component: "rdp".into(),
                packages: vec![InstalledPackage { name: "libx11".into(), version: "1".into() }],
            },
            ComponentPackages {
                component: "desktop".into(),
                packages: vec![InstalledPackage { name: "libx11".into(), version: "1".into() }],
            },
        ];
        assert_eq!(remove_component_packages(&mut components, "rdp"), 1);
        assert_eq!(components.len(), 1);
        assert_eq!(components[0].component, "desktop");
        assert_eq!(remove_component_packages(&mut components, "rdp"), 0);
    }

    #[test]
    fn owned_companions_are_appended_only_to_package_removal_steps() {
        let mut plan = super::super::plan::ActionPlan {
            summary: "Uninstall xrdp",
            steps: vec![
                super::super::plan::ActionStep {
                    id: "rpm-removal-check", title: "Check", command: "sudo rpm -e --test xrdp".into(),
                    effect: "Check", needs_root: true, undo_note: "No change",
                },
                super::super::plan::ActionStep {
                    id: "stop", title: "Stop", command: "sudo systemctl stop xrdp.service".into(),
                    effect: "Stop", needs_root: true, undo_note: "Start again",
                },
                super::super::plan::ActionStep {
                    id: "uninstall", title: "Remove", command: "sudo rpm -e xrdp".into(),
                    effect: "Remove", needs_root: true, undo_note: "Reinstall",
                },
            ],
            warnings: Vec::new(),
        };
        append_owned_removal_packages(&mut plan, &["xorgxrdp".into(), "bad;token".into()]);
        assert_eq!(plan.steps[0].command, "sudo rpm -e --test xrdp xorgxrdp");
        assert_eq!(plan.steps[1].command, "sudo systemctl stop xrdp.service");
        assert_eq!(plan.steps[2].command, "sudo rpm -e xrdp xorgxrdp");
    }

    #[test]
    fn untracked_removal_requires_explicit_choice() {
        assert!(uninstall_notice("xrdp", Ok(false))
            .contains("continue only if you choose to remove this package"));
        assert!(
            uninstall_notice("xrdp", Ok(true)).contains("recorded as installed by Server Launcher")
        );
    }

    #[test]
    fn ownership_is_cleared_only_for_packages_absent_from_the_scan() {
        let mut owned = vec![
            InstalledPackage {
                name: "xrdp".into(),
                version: "1".into(),
            },
            InstalledPackage {
                name: "xorgxrdp".into(),
                version: "1".into(),
            },
        ];
        let installed = vec![InstalledPackage {
            name: "xorgxrdp".into(),
            version: "1".into(),
        }];
        assert_eq!(forget_packages(&mut owned, &installed), 1);
        assert_eq!(
            owned
                .iter()
                .map(|package| package.name.as_str())
                .collect::<Vec<_>>(),
            ["xorgxrdp"]
        );
    }
}
