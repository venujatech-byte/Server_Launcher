mod cockpit_palette_guard_tests {
    use super::*;
    use crate::config::ConfigFile;
    use launcher_core::vault::{
        profile::{ColdProfile, ConfigRoot, ConfigRootResolution},
        Vault,
    };
    use std::{
        fs::{self, File, OpenOptions},
        os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt},
        path::Path,
    };

    const FACTOR: &str = "disposable palette fixture";
    const PROTECTED: &[u8] =
        br##"{"servers":[],"ssh_hosts":[],"theme":"dracula","accent_color":"#115599"}"##;
    const LEGACY: &[u8] =
        br##"{"servers":[],"ssh_hosts":[],"theme":"light","accent_color":"#aa4400"}"##;

    fn private_fixture() -> tempfile::TempDir {
        tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
    }

    fn private_dir(path: &Path) {
        fs::DirBuilder::new().mode(0o700).create(path).unwrap();
    }

    fn never_legacy() -> ConfigFile {
        panic!("ambient legacy settings are not eligible");
    }

    fn never_system() -> egui::Color32 {
        panic!("the safe or inherited palette must not probe desktop settings");
    }

    #[test]
    fn authenticated_parent_color_values_bypass_all_ambient_reads() {
        let fixture = private_fixture();
        let root = fixture.path();
        let profile = root.join("server-launcher");
        private_dir(&profile);
        let vault = profile.join(".launcher-vault");
        private_dir(&vault);
        let primary = vault.join("settings.slvault");
        Vault::create(&primary, FACTOR, PROTECTED).unwrap();
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(vault.join("active.v1"))
            .unwrap();
        let ambient = profile.join("servers.json");
        fs::write(&ambient, LEGACY).unwrap();

        assert!(guarded_cockpit_preferences(
            Some(root.as_os_str()),
            None,
            never_legacy,
            never_legacy
        )
        .is_none());
        let ConfigRootResolution::Resolved(trusted) =
            ConfigRoot::resolve(Some(root.as_os_str()), None).unwrap()
        else {
            panic!("expected fixture root");
        };
        let ColdProfile::Protected(lease) = trusted.cold_profile().unwrap() else {
            panic!("expected fixture vault");
        };
        let (_parent_lease, authenticated) = lease.unlock(FACTOR).unwrap();
        let owned: ConfigFile = serde_json::from_slice(&authenticated).unwrap();
        let inherited = cockpit_theme_info(
            |key| match key {
                "SERVER_LAUNCHER_ADB_THEME" => owned.theme.clone(),
                "SERVER_LAUNCHER_ADB_ACCENT" => owned.accent_color.clone(),
                _ => None,
            },
            || panic!("supplied colors must never consult storage, even under the parent's lock"),
            never_system,
        );
        assert_eq!(inherited.theme, "dracula");
        assert_eq!(inherited.accent, "#115599");
        let standalone = cockpit_theme_info(
            |_| None,
            || {
                guarded_cockpit_preferences(
                    Some(root.as_os_str()),
                    None,
                    never_legacy,
                    never_legacy,
                )
            },
            never_system,
        );
        assert_eq!(
            standalone.theme,
            crate::theme::ThemeMode::NocturnalCommand.id_str()
        );
        assert_ne!(standalone.accent, "#aa4400");
        assert_eq!(fs::read(&ambient).unwrap(), LEGACY);
    }

    #[test]
    fn damaged_symlinked_and_busy_profiles_never_read_legacy() {
        let fixture = private_fixture();
        let root = fixture.path().join("config");
        private_dir(&root);
        let profile = root.join("server-launcher");
        private_dir(&profile);
        private_dir(&profile.join(".launcher-vault"));
        let alias = fixture.path().join("alias");
        symlink(&root, &alias).unwrap();
        for path in [&root, &alias] {
            assert!(guarded_cockpit_preferences(
                Some(path.as_os_str()),
                None,
                never_legacy,
                never_legacy
            )
            .is_none());
        }
        let empty = fixture.path().join("busy");
        private_dir(&empty);
        let reserved = File::open(&empty).unwrap();
        reserved.try_lock().unwrap();
        assert!(guarded_cockpit_preferences(
            Some(empty.as_os_str()),
            None,
            never_legacy,
            never_legacy
        )
        .is_none());
    }

    #[test]
    fn missing_root_uses_only_first_use_fallback_and_discards_it_on_storage_drift() {
        let fixture = private_fixture();
        let missing = fixture.path().join("config");
        let home = fixture.path();
        let load_fallback = || serde_json::from_slice(LEGACY).unwrap();
        assert_eq!(
            guarded_cockpit_preferences(
                Some(missing.as_os_str()),
                Some(home.as_os_str()),
                never_legacy,
                load_fallback
            )
            .unwrap()
            .theme
            .as_deref(),
            Some("light"),
        );
        assert!(!missing.exists());
        let changed =
            guarded_cockpit_preferences(Some(missing.as_os_str()), None, never_legacy, || {
                private_dir(&missing);
                let profile = missing.join("server-launcher");
                private_dir(&profile);
                private_dir(&profile.join(".launcher-vault"));
                load_fallback()
            });
        assert!(changed.is_none());
    }

    #[test]
    fn inactive_standalone_preserves_legacy_colors_and_holds_the_root_lease() {
        let fixture = private_fixture();
        let root = fixture.path();
        let profile = root.join("server-launcher");
        private_dir(&profile);
        let path = profile.join("servers.json");
        fs::write(&path, LEGACY).unwrap();
        let load = || {
            let outside = File::open(root).unwrap();
            assert!(matches!(outside.try_lock().map_err(std::io::Error::from),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock));
            ConfigFile::load_from_file(&path)
        };
        let info = cockpit_theme_info(
            |_| None,
            || guarded_cockpit_preferences(Some(root.as_os_str()), None, load, never_legacy),
            never_system,
        );
        assert_eq!(info.theme, "light");
        assert_eq!(info.accent, "#aa4400");
        let local = guarded_cockpit_preferences(
            None,
            None,
            || ConfigFile::load_from_file(&path),
            never_legacy,
        );
        assert_eq!(local.unwrap().theme.as_deref(), Some("light"));
    }
}
