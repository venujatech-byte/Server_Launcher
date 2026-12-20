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

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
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

    fn capture(config: ConfigFile) -> Result<Self, String> {
        Self::capture_with(config, crate::remote_desktop::credentials::load)
    }

    fn capture_with(
        mut config: ConfigFile,
        desktop_password: impl Fn(&SshRemoteHost, crate::remote_desktop::credentials::DesktopProtocol) -> Result<Option<zeroize::Zeroizing<String>>, String>,
    ) -> Result<Self, String> {
        use crate::remote_desktop::credentials::DesktopProtocol;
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
                if let Some(mut value) = desktop_password(host, protocol)? {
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
        self.validate_settings(false)
    }

    fn validate_settings(&self, local_references: bool) -> Result<(), String> {
        crate::config::validate_ids(&self.config)?;
        if self.backup_version != 1 || self.credentials.len() != self.config.ssh_hosts.len() {
            return Err("Unrecognized or incomplete backup.".into());
        }
        for host in &self.config.ssh_hosts {
            let secrets = self.credentials.get(&host.id).ok_or("Missing backup entry.")?;
            if !host.password.is_empty()
                || (!local_references && crate::remote_desktop::credentials::references(host).next().is_some())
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

pub(super) fn valid_backup_passphrase(password: &str) -> bool {
    password.chars().count() >= 8 && !password.trim().is_empty()
}

#[test]
fn backup_passphrase_minimum_counts_characters() {
    assert!(!valid_backup_passphrase("123456é"));
    assert!(valid_backup_passphrase("1234567é"));
    assert!(!valid_backup_passphrase("        "));
}

impl LauncherApp {
    pub fn export_encrypted_backup(&self, path: &Path, password: &str) -> Result<(), String> {
        if self.config_load_error.is_some() {
            return Err("Resolve settings errors before exporting a full backup.".into());
        }
        if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("slbackup")) {
            return Err("Use a new .slbackup file.".into());
        }
        if !valid_backup_passphrase(password) { return Err("Use at least 8 characters for the backup passphrase.".into()); }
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

    #[cfg(target_os = "linux")]
    #[test]
    fn credential_references_are_private_to_the_active_payload() {
        let source = br#"{"servers":[],"ssh_hosts":[{"id":"host","name":"Host","host":"example.invalid","credential_ref":"AAAAAAAAAAAAAAAAAAAAAA=="}]}"#;
        assert!(admission::admit_for_runtime(source).is_err());
        let settings = admission::admit_bound_for_runtime(source).unwrap();
        assert!(admission::encode(&settings).is_err());
        let payload = active_payload::encode(&settings, &active_payload::LocalAuthority::default()).unwrap();
        assert!(PortableBackup::from_bytes(&payload).is_err());
        let decoded = active_payload::decode(&payload).unwrap();
        assert_eq!(decoded.settings.config.ssh_hosts[0].credential_ref.as_deref(), Some("AAAAAAAAAAAAAAAAAAAAAA=="));
        let mut settings = decoded.settings;
        settings.credentials.get_mut("host").unwrap().ssh = "synthetic vault password".into();
        let payload = active_payload::encode(&settings, &active_payload::LocalAuthority::default()).unwrap();
        let decoded = active_payload::decode(&payload).unwrap();
        assert_eq!(decoded.settings.credentials["host"].ssh, "synthetic vault password");
        settings.config.ssh_hosts[0].credential_ref = None;
        // The active decoder rejects a portable secret without its local binding.
        assert!(active_payload::decode(&active_payload::encode(&settings, &active_payload::LocalAuthority::default()).unwrap()).is_err());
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

// Admit only remote routes already supported by the protected runtime.
#[cfg(target_os = "linux")]
fn first_use_supported(config: &ConfigFile) -> Result<(), String> {
    use crate::remote_desktop::{
        credentials::DesktopProtocol,
        session::{bootstrap, protected_direct},
    };
    for host in &config.ssh_hosts {
        if host.key_path.trim().is_empty() && !host.use_agent && host.credential_ref.is_none() {
            return Err("Protection requires a saved SSH credential, key file or SSH agent for each SSH host.".into());
        }
        let routes = [
            (DesktopProtocol::Rdp, host.rdp.as_ref().filter(|profile| profile.enabled).map(|profile| profile.tunnel_via_ssh)),
            (DesktopProtocol::Vnc, host.vnc.as_ref().filter(|profile| profile.enabled).map(|profile| profile.tunnel_via_ssh)),
        ];
        for (protocol, tunnel) in routes {
            let Some(tunnel) = tunnel else { continue };
            // Review the route class; the owner will bind the actual target at launch.
            let target = tunnel.then_some(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
            protected_direct::route_scope(host, protocol, target).map_err(|error| error.to_string())?;
            bootstrap::encode_protected_owner(host, protocol, &config.remote_desktop)
                .map_err(|error| error.to_string())?;
        }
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
pub(super) struct MigrationTrust {
    path: PathBuf,
    hosts: Vec<SshRemoteHost>,
    pins: BTreeMap<String, String>,
}

#[cfg(target_os = "linux")]
impl MigrationTrust {
    fn read(path: PathBuf, hosts: Vec<SshRemoteHost>) -> Result<Self, String> {
        let pins = crate::remote_desktop::trust::migration_pins(&path, &hosts)
            .map_err(|_| "Legacy RDP trust includes a record that could not be verified for a saved connection.")?;
        Ok(Self { path, hosts, pins })
    }

    fn bind(&self, source_stamp: &[u8; 32]) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"Server Launcher first protection with RDP trust v1");
        hash.update(source_stamp);
        // Both fields have validated fixed lengths. BTreeMap gives stable order.
        for (scope, fingerprint) in &self.pins {
            hash.update(scope.as_bytes());
            hash.update(fingerprint.as_bytes());
        }
        hash.finalize().into()
    }

    pub(super) fn count(&self) -> usize {
        self.pins.len()
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        if crate::remote_desktop::trust::migration_pins(&self.path, &self.hosts)
            .is_ok_and(|current| current == self.pins)
        {
            for host in &self.hosts {
                verify_host_credentials(host)?;
            }
            Ok(())
        } else {
            Err("RDP trust changed during review. Reopen Server Launcher and review again.".into())
        }
    }

    fn authority(&self) -> Result<active_payload::LocalAuthority, String> {
        let rdp_pins = self.pins.iter().map(|(scope, pin)| {
            Ok((
                active_payload::Digest::try_from(scope.clone())?,
                active_payload::Digest::try_from(pin.clone())?,
            ))
        }).collect::<Result<_, &str>>()?;
        Ok(active_payload::LocalAuthority { rdp_pins })
    }
}

#[cfg(target_os = "linux")]
fn reviewed_first_use(source: &[u8]) -> Result<(zeroize::Zeroizing<Vec<u8>>, BackupPreview), String> {
    let mut admitted = admission::admit_migration_source(source)?;
    if admitted.config.declares_unknown_format() {
        return Err("This version cannot protect the selected settings format.".into());
    }
    first_use_supported(&admitted.config)?;
    verify_local_credentials(&admitted.config)?;
    admitted.credentials = PortableBackup::capture_with(admitted.config.clone(), crate::remote_desktop::credentials::load_exact)?.credentials;
    let preview = BackupPreview::new(&admitted.config, false);
    Ok((active_payload::encode(&admitted, &active_payload::LocalAuthority::default())?, preview))
}

#[cfg(target_os = "linux")]
fn verify_local_credentials(config: &ConfigFile) -> Result<(), String> {
    for host in &config.ssh_hosts {
        verify_host_credentials(host)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn verify_host_credentials(host: &SshRemoteHost) -> Result<(), String> {
    use crate::remote_desktop::credentials::{load_exact, DesktopProtocol};
    let unavailable = || "A saved login could not be verified for its exact host or desktop binding.".to_owned();
    if let Some(reference) = &host.credential_ref {
        if !crate::remote::is_sshpass_available() {
            return Err("Install sshpass before protecting a profile that uses saved SSH passwords.".into());
        }
        let password = zeroize::Zeroizing::new(crate::ssh_credentials::load(reference, &crate::ssh_credentials::binding(host))
            .map_err(|_| unavailable())?);
        if password.is_empty() || password.len() > 4096 || password.contains(['\n', '\r', '\0']) {
            return Err("A saved SSH password is invalid for the protected SSH transport.".into());
        }
    }
    for protocol in DesktopProtocol::ALL {
        if let Some(password) = load_exact(host, protocol).map_err(|_| unavailable())? {
            if password.is_empty() || password.len() > 4096 {
                return Err(unavailable());
            }
            if protocol == DesktopProtocol::Vnc && host.vnc.as_ref().is_some_and(|profile| {
                if profile.username.trim().is_empty() {
                    password.len() > 8
                } else {
                    !profile.tunnel_via_ssh || profile.username.len() > 1024 || password.len() > 4096
                }
            }) {
                return Err("A saved VNC login cannot be used with its configured authentication or tunnel.".into());
            }
        }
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
    let (current, _) = reviewed_first_use(&current)?;
    let mut trust = None;
    let stamp = root.inspect_migration(|source| {
        let (saved, _) = reviewed_first_use(source)?;
        if current == saved {
            let hosts = cold_startup::admitted_config(&saved)?.ssh_hosts;
            trust = Some(MigrationTrust::read(root.legacy_settings_path(), hosts)?);
            Ok(())
        } else {
            Err("Save or discard your current changes before restarting for protection.".into())
        }
    })?;
    Ok(trust.ok_or("Could not review RDP trust for migration.")?.bind(&stamp))
}

#[cfg(target_os = "linux")]
#[allow(dead_code)] // The Linux edition supplies the only first-use UI.
pub(super) fn review_first_protection(
    root: launcher_core::vault::profile::ConfigRoot,
    expected: &[u8; 32],
) -> Result<(launcher_core::vault::profile::ReviewedMigration, BackupPreview, MigrationTrust), String> {
    let path = root.legacy_settings_path();
    let (review, (preview, trust)) = root.review_migration(|source| {
        let (payload, preview) = reviewed_first_use(source)?;
        let settings = active_payload::decode(&payload)?.settings;
        let trust = MigrationTrust::read(path, settings.config.ssh_hosts.clone())?;
        let candidate = active_payload::encode(&settings, &trust.authority()?)?;
        Ok((candidate, (preview, trust)))
    })?;
    if &trust.bind(&review.source_stamp()) != expected {
        return Err("The saved settings changed during restart. Nothing was protected. Open Server Launcher and review again.".into());
    }
    Ok((review, preview, trust))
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
