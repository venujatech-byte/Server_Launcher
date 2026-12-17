use super::*;

/// A preview contains counts only. Never retain a decrypted backup in egui state.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BackupPreview {
    pub servers: usize,
    pub ssh_hosts: usize,
    pub adb_devices: usize,
    pub scripts: usize,
    pub saved_commands: usize,
    pub downloads: usize,
    pub autostart_items: usize,
    pub encrypted: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableBackup {
    backup_version: u8,
    config: ConfigFile,
    #[serde(deserialize_with = "unique_credentials")]
    credentials: BTreeMap<String, BackupSecrets>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupSecrets {
    ssh: String,
    rdp: String,
    vnc: String,
}

fn unique_credentials<'de, D>(deserializer: D) -> Result<BTreeMap<String, BackupSecrets>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::{Error, MapAccess, Visitor};
    struct UniqueCredentials;
    impl<'de> Visitor<'de> for UniqueCredentials {
        type Value = BTreeMap<String, BackupSecrets>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a unique credential map")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((id, secrets)) = map.next_entry()? {
                if entries.insert(id, secrets).is_some() {
                    return Err(A::Error::custom("Duplicate backup credential ID."));
                }
            }
            Ok(entries)
        }
    }
    deserializer.deserialize_map(UniqueCredentials)
}

impl Drop for BackupSecrets {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.ssh.zeroize();
        self.rdp.zeroize();
        self.vnc.zeroize();
    }
}

impl PortableBackup {
    fn open_reviewed(
        path: &Path,
        password: &str,
        confirm: impl FnOnce(&BackupPreview) -> bool,
    ) -> Result<Option<Self>, String> {
        use launcher_core::vault::Vault;
        let data = Vault::open(path)?.unlock(password)?.read()?;
        let backup = Self::from_bytes(&data)?;
        drop(data);
        Ok(confirm(&BackupPreview::new(&backup.config, true)).then_some(backup))
    }

    fn merge_into(mut self, app: &mut LauncherApp) -> Result<(usize, usize), String> {
        use crate::remote_desktop::credentials::{DesktopProtocol, StagedCredentials};
        use zeroize::Zeroizing;

        // The legacy writer stages and rolls back SSH secrets during the save.
        // Stage desktop secrets separately so a rejected merge discards them too.
        let mut desktop = StagedCredentials::default();
        for host in &mut self.config.ssh_hosts {
            let secrets = self.credentials.get_mut(&host.id).ok_or("Missing backup entry.")?;
            desktop.stage(host, DesktopProtocol::Rdp, Zeroizing::new(std::mem::take(&mut secrets.rdp)))?;
            desktop.stage(host, DesktopProtocol::Vnc, Zeroizing::new(std::mem::take(&mut secrets.vnc)))?;
        }
        for host in &mut self.config.ssh_hosts {
            let secrets = self.credentials.get_mut(&host.id).ok_or("Missing backup entry.")?;
            host.password = std::mem::take(&mut secrets.ssh);
        }
        let result = app.merge_config(self.config, true)?;
        desktop.keep();
        Ok(result)
    }

    fn capture(mut config: ConfigFile) -> Result<Self, String> {
        use crate::remote_desktop::credentials::{load, DesktopProtocol};
        let mut credentials = BTreeMap::new();
        for host in &mut config.ssh_hosts {
            // Never export a reference to another machine's OS credential store.
            let mut secrets = BackupSecrets { ssh: std::mem::take(&mut host.password), rdp: String::new(), vnc: String::new() };
            if let Some(reference) = host.credential_ref.take() {
                if secrets.ssh.is_empty() {
                    secrets.ssh = crate::ssh_credentials::load(&reference, &crate::ssh_credentials::binding(host))?;
                }
            }
            for (protocol, field) in [(DesktopProtocol::Rdp, &mut secrets.rdp), (DesktopProtocol::Vnc, &mut secrets.vnc)] {
                if let Some(mut value) = load(host, protocol)? {
                    *field = std::mem::take(&mut *value);
                }
            }
            if let Some(p) = &mut host.rdp { p.credential_ref = None; }
            if let Some(p) = &mut host.vnc { p.credential_ref = None; }
            credentials.insert(host.id.clone(), secrets);
        }
        let backup = Self { backup_version: 1, config, credentials };
        backup.validate()?;
        Ok(backup)
    }

    fn from_bytes(data: &[u8]) -> Result<Self, String> {
        let backup: Self = serde_json::from_slice(data).map_err(|_| "Invalid backup data.")?;
        backup.validate()?;
        Ok(backup)
    }

    fn validate(&self) -> Result<(), String> {
        crate::config::validate_ids(&self.config)?;
        if self.backup_version != 1 || self.credentials.len() != self.config.ssh_hosts.len() {
            return Err("Unrecognized or incomplete backup.".into());
        }
        for host in &self.config.ssh_hosts {
            let secrets = self.credentials.get(&host.id).ok_or("Missing backup entry.")?;
            if !host.password.is_empty() || crate::remote_desktop::credentials::references(host).next().is_some()
                || (host.rdp.is_none() && !secrets.rdp.is_empty())
                || (host.vnc.is_none() && !secrets.vnc.is_empty()) {
                return Err("Invalid backup credential mapping.".into());
            }
        }
        Ok(())
    }
}

fn write_verified_backup(path: &Path, password: &str, data: &[u8]) -> Result<(), String> {
    use launcher_core::vault::Vault;
    Vault::create(path, password, data)?;
    if Vault::open(path)?.unlock(password)?.read()?.as_slice() != data {
        return Err("Written backup did not match the requested data.".into());
    }
    Ok(())
}

impl LauncherApp {
    pub fn export_encrypted_backup(&self, path: &Path, password: &str) -> Result<(), String> {
        if self.config_load_error.is_some() {
            return Err("Resolve settings errors before exporting a full backup.".into());
        }
        if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("slbackup")) {
            return Err("Use a new .slbackup file.".into());
        }
        if password.trim().is_empty() { return Err("Enter a backup passphrase.".into()); }
        #[cfg(target_os = "linux")]
        if let AppSettingsStorage::Protected(protected) = &self.settings_storage {
            return protected.export_saved_backup(path, password);
        }
        self.require_legacy_settings_access()?;
        let backup = PortableBackup::capture(self.build_config_snapshot(self.ssh_hosts.clone()))?;
        let data = zeroize::Zeroizing::new(serde_json::to_vec(&backup).map_err(|_| "Cannot serialize backup.")?);
        write_verified_backup(path, password, &data)
    }

    pub fn review_backup(
        &mut self,
        path: &Path,
        password: &str,
        confirm: impl FnOnce(&BackupPreview) -> bool,
    ) -> Result<String, String> {
        self.require_legacy_settings_access()?;
        if path.extension().is_some_and(|s| s.eq_ignore_ascii_case("json")) {
            let config = Self::read_json(path, crate::config::parse_import)?.0;
            let preview = BackupPreview::new(&config, false);
            return Ok(format!(
                "Legacy JSON contains {} servers, {} SSH hosts, {} ADB devices, {} scripts and {} saved commands. Use Import legacy JSON to apply it.",
                preview.servers, preview.ssh_hosts, preview.adb_devices, preview.scripts, preview.saved_commands,
            ));
        }
        let Some(backup) = PortableBackup::open_reviewed(path, password, confirm)? else {
            return Ok("Review cancelled.".into());
        };
        let (added, updated) = backup.merge_into(self)?;
        Ok(format!("Backup merged. Added {added} records and updated {updated}."))
    }
}

impl BackupPreview {
    pub(super) fn new(cfg: &ConfigFile, encrypted: bool) -> Self {
        Self {
            servers: cfg.servers.len(),
            ssh_hosts: cfg.ssh_hosts.len(),
            adb_devices: cfg.adb_devices.len(),
            scripts: cfg.scripts.len(),
            saved_commands: cfg.saved_commands.len(),
            downloads: cfg.package_downloads.values().map(Vec::len).sum(),
            autostart_items: cfg.servers.iter().filter(|s| s.autostart).count()
                + cfg.scripts.iter().filter(|s| s.autostart).count(),
            encrypted,
        }
    }
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    #[test]
    fn readable_exports_never_overwrite_or_impersonate_encrypted_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export.json");
        let export = |to: &Path, n| LauncherApp::export_json(to, &[n], "backup.json");
        export(&path, 1).unwrap();
        assert!(export(&path, 2).unwrap_err().contains("Choose a new name"));
        let actual = std::fs::read(&path).unwrap();
        assert_eq!(actual, serde_json::to_vec_pretty(&[1]).unwrap());
        for ext in ["slbackup", "SLVAULT", "slarchive", "SlArChIvE"] {
            let reserved = path.with_extension(ext);
            assert!(export(&reserved, 3).unwrap_err().contains("readable JSON"));
            assert!(!reserved.exists());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, PermissionsExt};
            let link = path.with_file_name("link.json");
            symlink(&path, &link).unwrap();
            assert!(export(&link, 4).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), actual);
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn portable_backup_rejects_duplicate_credential_ids() {
        let secret = r#"{"ssh":"fixture","rdp":"","vnc":""}"#;
        let payload = |credential_entries: &str| format!(
            r#"{{"backup_version":1,"config":{{"servers":[],"ssh_hosts":[{{"id":"host","name":"Fixture","host":"example.invalid"}}]}},"credentials":{{{credential_entries}}}}}"#
        );
        let entry = format!(r#""host":{secret}"#);
        assert!(PortableBackup::from_bytes(payload(&entry).as_bytes()).is_ok());
        assert!(PortableBackup::from_bytes(payload(&format!("{entry},{entry}")).as_bytes()).is_err());
    }

    #[test]
    fn portable_backup_requires_approval_after_authentication() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.slbackup");
        let password = "an example passphrase";
        let backup = PortableBackup::capture(ConfigFile::default()).unwrap();
        write_verified_backup(&path, password, &serde_json::to_vec(&backup).unwrap()).unwrap();
        assert!(PortableBackup::open_reviewed(&path, "wrong", |_| {
            panic!("an unauthenticated backup must not reach review")
        }).is_err());
        assert!(PortableBackup::open_reviewed(&path, password, |preview| {
            assert!(preview.encrypted);
            assert_eq!(preview.servers, 0);
            false
        }).unwrap().is_none());
        assert!(PortableBackup::open_reviewed(&path, password, |_| true).unwrap().is_some());
    }

    #[test]
    fn portable_backup_separates_secrets_and_rejects_missing_mappings() {
        let cfg: ConfigFile = serde_json::from_str(r#"{
            "servers":[{"key":"a","name":"A","command":"example","env":{"API":"test"},"headers":{"Token":"test"}}],
            "ssh_hosts":[{"id":"h","name":"Example","host":"example.invalid","password":"fixture"}]
        }"#).unwrap();
        let mut backup = PortableBackup::capture(cfg).unwrap();
        assert!(backup.config.ssh_hosts[0].password.is_empty());
        assert_eq!(backup.credentials["h"].ssh, "fixture");
        assert_eq!(backup.config.servers[0].headers["Token"], "test");
        backup.credentials.clear();
        assert!(backup.validate().is_err());
    }
}

#[path = "admission.rs"]
mod admission;

#[cfg(target_os = "linux")]
#[path = "active_payload.rs"]
mod active_payload;

/// Prepare a strict portable candidate without reading a file or resolving a
/// credential. This excludes saved SSH/RDP/VNC authentication, not arbitrary
/// sensitive values in commands, environment variables or opaque extensions.
/// A candidate is not permission to activate, archive or replace anything.
#[allow(dead_code)] // The active writer/cutover is not wired.
pub(super) fn prepare_credential_free_settings(
    source: &[u8],
) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    admission::encode(&admission::admit_for_runtime(source)?)
}

/// A cold, explicit review. Do not hydrate OS references or substitute
/// defaults for unreadable settings. Re-run the normal unlock decoder before
/// offering a counts-only preview; the caller must still confirm separately.
#[cfg(target_os = "linux")]
#[allow(dead_code)] // Production enrollment remains gated on compatibility.
pub(super) fn review_protection(
    root: launcher_core::vault::profile::ConfigRoot,
) -> Result<(launcher_core::vault::profile::ReviewedMigration, BackupPreview), String> {
    root.review_migration(|source| reviewed_config(source, |_| Ok(())))
}

#[cfg(target_os = "linux")]
fn reviewed_config(
    source: &[u8],
    eligibility: impl FnOnce(&ConfigFile) -> Result<(), String>,
) -> Result<(zeroize::Zeroizing<Vec<u8>>, BackupPreview), String> {
    let payload = prepare_credential_free_settings(source)?;
    let config = cold_startup::admitted_config(&payload)?;
    if config.declares_unknown_format() {
        return Err("This version cannot protect the selected settings format.".into());
    }
    eligibility(&config)?;
    Ok((payload, BackupPreview::new(&config, false)))
}

// Start conservatively with local profiles only. This is a feature gate,
// not a statement that serializable remote or autostart data is invalid.
#[cfg(target_os = "linux")]
fn first_use_supported(config: &ConfigFile) -> Result<(), String> {
    if !config.ssh_hosts.is_empty()
        || !config.adb_devices.is_empty()
        || !config.docker_sudo_hosts.is_empty()
        || config.package_downloads.keys().any(|key| key != "local")
        || config.scripts.iter().any(|script| script.host_id.is_some())
        || config.saved_commands.iter().any(|command| command.host_id.is_some())
    {
        return Err("First-time protection currently supports local profiles only, without SSH, remote desktop or device dependencies.".into());
    }
    if config.app_autostart
        || config.servers.iter().any(|server| server.autostart)
        || config.scripts.iter().any(|script| script.autostart)
    {
        return Err("First-time protection does not yet support profiles using automatic startup.".into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[allow(dead_code)] // The Linux edition supplies the only first-use UI.
pub(super) fn inspect_first_protection(
    root: &launcher_core::vault::profile::ConfigRoot,
    snapshot: &ConfigFile,
) -> Result<[u8; 32], String> {
    let current = zeroize::Zeroizing::new(serde_json::to_vec(snapshot)
        .map_err(|_| "Could not verify the current settings.")?);
    let (current, _) = reviewed_config(&current, first_use_supported)?;
    root.inspect_migration(|source| {
        let (saved, _) = reviewed_config(source, first_use_supported)?;
        if current == saved {
            Ok(())
        } else {
            Err("Save or discard your current changes before restarting for protection.".into())
        }
    })
}

#[cfg(target_os = "linux")]
#[allow(dead_code)] // The Linux edition supplies the only first-use UI.
pub(super) fn review_first_protection(
    root: launcher_core::vault::profile::ConfigRoot,
    expected: &[u8; 32],
) -> Result<(launcher_core::vault::profile::ReviewedMigration, BackupPreview), String> {
    let (review, preview) = root.review_migration(|source| reviewed_config(source, first_use_supported))?;
    if !review.matches_source(expected) {
        return Err("The saved settings changed during restart. Nothing was protected. Open Server Launcher and review again.".into());
    }
    Ok((review, preview))
}

#[cfg(test)]
#[path = "migration_fixtures.rs"]
mod migration_fixtures;

#[cfg(test)]
#[path = "restore_fixtures.rs"]
mod restore_fixtures;

#[cfg(test)]
#[path = "rotation_fixtures.rs"]
mod rotation_fixtures;

#[cfg(test)]
#[path = "bound_credential_fixtures.rs"]
mod bound_credential_fixtures;

#[cfg(test)]
#[path = "package_admission_fixtures.rs"]
mod package_admission_fixtures;

#[cfg(all(test, target_os = "linux"))]
#[path = "first_protection_fixtures.rs"]
mod first_protection_fixtures;

#[cfg(all(test, target_os = "linux"))]
#[path = "cold_activation_fixtures.rs"]
mod cold_activation_fixtures;

#[cfg(target_os = "linux")]
#[path = "cold_startup.rs"]
#[allow(dead_code)] // Includes experimental and test-only entry points.
pub(super) mod cold_startup;


#[cfg(any(target_os = "linux", test))]
#[path = "restore_plan.rs"]
mod restore_plan;

#[cfg(target_os = "linux")]
#[path = "protected_restore.rs"]
pub(super) mod protected_restore;

#[cfg(target_os = "linux")]
#[path = "../ui_kit/settings/protected_restore.rs"]
pub(crate) mod restore_panel;
