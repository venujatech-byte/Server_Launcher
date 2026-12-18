//! The reviewed Linux first-use transaction through its setup controls.
//! Runs only inside the existing startup lab's disposable profile.

use super::{private_dir, require, ColdStartup, ColdStartupBlock, FACTOR, FIXTURE};
use crate::app::{
    first_protection::fixtures::confirm_ui,
    runtime_settings::RuntimeSettings,
    storage_backup::{inspect_first_protection, review_first_protection},
    ConfigFile,
};
use launcher_core::vault::{
    profile::{ConfigRoot, ConfigRootResolution, LegacyAccess},
    Vault,
};
use std::{
    fs::{self, Metadata, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

pub(super) struct Evidence {
    legacy: Metadata,
    archive_path: PathBuf,
    archive: Vec<u8>,
}

pub(super) fn review_and_publish(config_home: &Path, legacy: &Path) -> io::Result<Evidence> {
    refuse_saved_reference(config_home)?;
    let original = fs::symlink_metadata(legacy)?;
    let profile = legacy
        .parent()
        .ok_or_else(|| io::Error::other("No fixture profile."))?;
    let held = LegacyAccess::reserve(legacy)?
        .ok_or_else(|| io::Error::other("The fixture legacy lease was not held."))?;
    let mut snapshot = serde_json::from_slice::<ConfigFile>(FIXTURE)?;
    (snapshot.theme, snapshot.journal_refresh_interval) =
        RuntimeSettings::load(&snapshot).saved_fields();
    let stamp =
        inspect_first_protection(&resolve(config_home)?, &snapshot).map_err(io::Error::other)?;
    require(
        review_first_protection(resolve(config_home)?, &stamp).is_err(),
        "Review ran while the legacy fixture lease was still held.",
    )?;
    only_legacy(profile)?;
    drop(held);

    let (cancel, preview, _) =
        review_first_protection(resolve(config_home)?, &stamp).map_err(io::Error::other)?;
    require(
        !preview.encrypted && preview.servers == 0 && preview.ssh_hosts == 0,
        "Fixture protection reviewed an unexpected settings generation.",
    )?;
    drop(cancel);
    only_legacy(profile)?;
    let (review, fresh_preview, trust) =
        review_first_protection(resolve(config_home)?, &stamp).map_err(io::Error::other)?;
    require(
        fresh_preview == preview,
        "Protection review changed after cancellation.",
    )?;
    confirm_ui(legacy, config_home, review, fresh_preview, trust, FACTOR)?;
    require(
        matches!(
            ColdStartup::admit(&resolve(config_home)?, None),
            ColdStartup::Blocked(ColdStartupBlock::UnlockRequired)
        ) && LegacyAccess::reserve(legacy).is_err(),
        "Reviewed protection did not require a fresh login or allowed legacy fallback.",
    )?;
    let archive_path = profile.join(".launcher-vault/before-protection.slarchive");
    let archive = fs::read(&archive_path)?;
    let evidence = Evidence {
        legacy: original,
        archive_path,
        archive,
    };
    evidence.verify_legacy(legacy)?;
    evidence.verify_archive()?;
    Ok(evidence)
}

impl Evidence {
    fn verify_legacy(&self, path: &Path) -> io::Result<()> {
        let actual = fs::symlink_metadata(path)?;
        require(
            (actual.dev(), actual.ino(), actual.mode())
                == (self.legacy.dev(), self.legacy.ino(), self.legacy.mode())
                && fs::read(path)? == FIXTURE,
            "Reviewed protection changed the original legacy settings.",
        )
    }

    fn verify_archive(&self) -> io::Result<()> {
        let info = fs::symlink_metadata(&self.archive_path)?;
        let original = Vault::open(&self.archive_path)
            .and_then(|archive| archive.unlock(FACTOR))
            .and_then(|archive| archive.read())
            .map_err(io::Error::other)?;
        require(
            info.is_file()
                && info.mode() & 0o777 == 0o600
                && info.nlink() == 1
                && fs::read(&self.archive_path)? == self.archive
                && !self
                    .archive
                    .windows(FIXTURE.len())
                    .any(|part| part == FIXTURE)
                && original.as_slice() == FIXTURE,
            "The verified creation archive did not preserve the exact original.",
        )
    }

    pub(super) fn verify_after_rotation(
        self,
        legacy: &Path,
        active_factor: &str,
    ) -> io::Result<()> {
        self.verify_legacy(legacy)?;
        self.verify_archive()?;
        require(
            active_factor != FACTOR
                && Vault::open(&self.archive_path)
                    .map_err(io::Error::other)?
                    .unlock(active_factor)
                    .is_err(),
            "The creation archive unexpectedly followed the active password change.",
        )?;
        println!("Reviewed first-protection lab: refused a saved credential reference, verified the exact original and encrypted creation archive, and preserved that archive through active password rotation.");
        Ok(())
    }
}

fn resolve(root: &Path) -> io::Result<ConfigRoot> {
    let ConfigRootResolution::Resolved(selected) =
        ConfigRoot::resolve(Some(root.as_os_str()), None)?
    else {
        return Err(io::Error::other(
            "The disposable protection root is absent.",
        ));
    };
    Ok(selected)
}

fn only_legacy(profile: &Path) -> io::Result<()> {
    let mut entries = fs::read_dir(profile)?;
    require(
        entries
            .next()
            .transpose()?
            .is_some_and(|entry| entry.file_name() == "servers.json")
            && entries.next().transpose()?.is_none(),
        "Unconfirmed protection changed the fixture profile files.",
    )
}

fn refuse_saved_reference(parent: &Path) -> io::Result<()> {
    const UNSUPPORTED: &[u8] = br#"{"servers":[],"ssh_hosts":[{"id":"unsupported","name":"Disposable only","host":"fixture.invalid","credential_ref":"synthetic-no-provider-lookup"}]}"#;
    let home = tempfile::Builder::new()
        .prefix("unsupported-protection.")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let profile = home.path().join("server-launcher");
    private_dir(&profile)?;
    let legacy = profile.join("servers.json");
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&legacy)?
        .write_all(UNSUPPORTED)?;
    let refused = review_first_protection(resolve(home.path())?, &[0; 32]).err();
    require(
        refused.as_deref() == Some("Settings contain an inline password or an unsupported saved credential reference.")
            && fs::read(legacy)? == UNSUPPORTED
            && matches!(
                ColdStartup::admit(&resolve(home.path())?, None),
                ColdStartup::Inactive(_)
            ),
        "A saved credential reference was not safely refused before activation.",
    )?;
    only_legacy(&profile)
}
