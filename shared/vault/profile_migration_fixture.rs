use super::*;
use crate::vault::{
    profile::{ColdProfile, ConfigRootResolution, LegacyAccess},
    Vault,
};
use std::{
    fs,
    io::Write,
    os::unix::fs::{symlink, DirBuilderExt, MetadataExt, OpenOptionsExt},
};

const PASSWORD: &str = "synthetic disposable passphrase";
const LEGACY: &[u8] = br#"{ "source": "preserve my exact whitespace" }"#;
const PAYLOAD: &[u8] = br#"{"typed":"validated fixture"}"#;

struct Fixture(tempfile::TempDir);

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        fs::DirBuilder::new()
            .mode(0o700)
            .create(home.path().join("server-launcher"))
            .unwrap();
        let fixture = Self(home);
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(fixture.path("servers.json"))
            .unwrap()
            .write_all(LEGACY)
            .unwrap();
        fixture
    }

    fn root(&self) -> ConfigRoot {
        let ConfigRootResolution::Resolved(root) =
            ConfigRoot::resolve(Some(self.0.path().as_os_str()), None).unwrap()
        else {
            panic!("fixture root missing")
        };
        root
    }

    fn path(&self, child: &str) -> std::path::PathBuf {
        self.0.path().join("server-launcher").join(child)
    }

    fn prepare(&self) -> Result<ReviewedMigration> {
        let (ticket, count) = self.root().review_migration(|source| {
            assert_eq!(source, LEGACY);
            Ok((Zeroizing::new(PAYLOAD.to_vec()), source.len()))
        })?;
        assert_eq!(count, LEGACY.len());
        Ok(ticket)
    }

    fn assert_unmodified(&self) {
        let source = self.path("servers.json");
        assert_eq!(fs::read(&source).unwrap(), LEGACY);
        assert!(!self.path(".launcher-vault").exists());
        if fs::symlink_metadata(self.path(".launcher-vault.preparing")).is_ok() {
            assert!(LegacyAccess::reserve(&source).is_err());
            assert!(self.root().cold_profile().is_err());
        } else {
            assert!(LegacyAccess::reserve(&source).unwrap().is_some());
            assert!(matches!(self.root().cold_profile().unwrap(), ColdProfile::Inactive(_)));
        }
    }
}

#[test]
fn failed_preflight_cancel_invalid_factor_and_existing_stage_preserve_legacy() {
    let f = Fixture::new();
    let error = f
        .root()
        .review_migration::<()>(|_| Err("unsupported credentials".into()));
    assert!(matches!(error, Err(msg) if msg == "unsupported credentials"));
    let access = LegacyAccess::reserve(&f.path("servers.json"))
        .unwrap()
        .unwrap();
    assert!(matches!(f.prepare(), Err(reason) if reason == PROFILE_BUSY));
    drop(access);
    let cancelled = f.prepare().unwrap();
    assert!(LegacyAccess::reserve(&f.path("servers.json")).is_err());
    assert!(f.root().cold_profile().is_err());
    drop(cancelled);
    assert!(f.prepare().unwrap().confirm("too short").is_err());
    f.assert_unmodified();
    assert_eq!(fs::read_dir(f.path("")).unwrap().count(), 1);
    let pending = f.prepare().unwrap();
    let prior = f.path(".launcher-vault.preparing");
    fs::write(&prior, b"manual evidence").unwrap();
    assert_eq!(pending.confirm(PASSWORD).unwrap_err(), STAGE_PRESENT);
    f.assert_unmodified();
    assert_eq!(fs::read(prior).unwrap(), b"manual evidence");
}

#[test]
fn existing_preparation_refuses_review_without_touching_evidence() {
    for choice in 0..3 {
        let f = Fixture::new();
        let prior = f.path(".launcher-vault.preparing");
        match choice {
            0 => fs::write(&prior, b"retained evidence").unwrap(),
            1 => symlink("absent fixture target", &prior).unwrap(),
            _ => {
                fs::DirBuilder::new().mode(0o700).create(&prior).unwrap();
                fs::write(
                    prior.join("before-protection.slarchive"),
                    b"retained archive",
                )
                .unwrap();
            }
        }
        let inode = fs::symlink_metadata(&prior).unwrap().ino();
        let review = f.root().review_migration::<()>(|_| {
            panic!("an occupied preparation path must be checked before preparing settings")
        });
        assert!(matches!(review, Err(reason) if reason.contains("previous protection attempt")));
        assert_eq!(fs::symlink_metadata(&prior).unwrap().ino(), inode);
        match choice {
            0 => assert_eq!(fs::read(&prior).unwrap(), b"retained evidence"),
            1 => assert_eq!(
                fs::read_link(&prior).unwrap(),
                std::path::Path::new("absent fixture target")
            ),
            _ => assert_eq!(
                fs::read(prior.join("before-protection.slarchive")).unwrap(),
                b"retained archive"
            ),
        }
        f.assert_unmodified();
    }
}

#[test]
fn preparation_appearing_during_review_prevents_a_confirmation_ticket() {
    let f = Fixture::new();
    let prior = f.path(".launcher-vault.preparing");
    let review = f.root().review_migration(|_| {
        fs::write(&prior, b"retained while review was running").unwrap();
        Ok((Zeroizing::new(PAYLOAD.to_vec()), ()))
    });
    assert!(matches!(review, Err(reason) if reason.contains("previous protection attempt")));
    assert_eq!(
        fs::read(prior).unwrap(),
        b"retained while review was running"
    );
    f.assert_unmodified();
}

#[test]
fn staging_inspection_error_is_not_treated_as_a_missing_entry() {
    let f = Fixture::new();
    // A descriptor that is not a directory yields an inspection error,
    // unlike a genuinely absent child in the actual profile directory.
    let unusable_parent = File::open(f.path("servers.json")).unwrap();
    assert_eq!(
        require_free_staging_entry(&unusable_parent).unwrap_err(),
        STAGE_UNKNOWN
    );
    f.assert_unmodified();
}

#[test]
fn replaced_or_rewritten_settings_refuse_even_identical_bytes_and_name_drift() {
    for choice in 0..3 {
        let f = Fixture::new();
        let ticket = f.prepare().unwrap();
        let path = f.path("servers.json");
        match choice {
            0 => {
                fs::rename(&path, f.path("prior")).unwrap();
                fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .mode(0o600)
                    .open(&path)
                    .unwrap()
                    .write_all(LEGACY)
                    .unwrap();
            }
            1 => {
                fs::write(&path, b"mutated by another program").unwrap();
            }
            _ => {
                let old = f.0.path().join("old");
                fs::rename(f.path(""), &old).unwrap();
                fs::DirBuilder::new()
                    .mode(0o700)
                    .create(f.path(""))
                    .unwrap();
                fs::write(&path, b"new unrelated directory").unwrap();
            }
        }
        let current = fs::read(&path).unwrap();
        assert!(ticket.confirm(PASSWORD).is_err());
        assert_eq!(fs::read(path).unwrap(), current);
        assert!(!f.path(".launcher-vault").exists());
        assert!(!f.path(".launcher-vault.preparing").exists());
    }
}

#[test]
fn complete_review_publishes_authenticated_native_primary_and_independent_archive() {
    let f = Fixture::new();
    let original = f.path("servers.json");
    let identity = fs::metadata(&original).unwrap().ino();
    f.prepare().unwrap().confirm(PASSWORD).unwrap();
    assert_eq!(fs::read(&original).unwrap(), LEGACY);
    assert_eq!(fs::metadata(&original).unwrap().ino(), identity);
    assert!(LegacyAccess::reserve(&original).is_err());
    assert!(!f.path(".launcher-vault.preparing").exists());
    let archive = f.path(".launcher-vault/before-protection.slarchive");
    let primary = f.path(".launcher-vault/settings.slvault");
    for (path, expected) in [(archive.as_path(), LEGACY), (primary.as_path(), PAYLOAD)] {
        assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, 0o600);
        assert!(!fs::read(path)
            .unwrap()
            .windows(expected.len())
            .any(|window| window == expected));
        assert_eq!(
            Vault::open(path)
                .unwrap()
                .unlock(PASSWORD)
                .unwrap()
                .read()
                .unwrap()
                .as_slice(),
            expected
        );
    }
    assert_eq!(
        fs::metadata(f.path(".launcher-vault/active.v1"))
            .unwrap()
            .len(),
        0
    );
    let ColdProfile::Protected(reopen) = f.root().cold_profile().unwrap() else {
        panic!("expected protected reopen")
    };
    let (_, data) = reopen.unlock(PASSWORD).unwrap();
    assert_eq!(data.as_slice(), PAYLOAD);
    assert!(f.prepare().is_err());
}

#[test]
fn late_destination_collision_never_clobbers_an_existing_directory() {
    let f = Fixture::new();
    let ticket = f.prepare().unwrap();
    let source = ticket.profile.pin_legacy_source(&ticket.home).unwrap();
    let stage = source
        .stage_at(&ticket.home, PENDING, PASSWORD, |_| {
            Ok(Zeroizing::new(PAYLOAD.to_vec()))
        })
        .unwrap();
    stage.archive_original(PASSWORD).unwrap();
    let target = f.path(".launcher-vault");
    let result = stage.publish_checked(&ticket.home, PASSWORD, |_| {
        fs::create_dir(&target)?;
        fs::write(target.join("sentinel"), b"not owned by this transaction")
    });
    assert!(result.is_err());
    assert_eq!(
        fs::read(target.join("sentinel")).unwrap(),
        b"not owned by this transaction"
    );
    assert!(f
        .path(".launcher-vault.preparing/before-protection.slarchive")
        .is_file());
    assert_eq!(fs::read(f.path("servers.json")).unwrap(), LEGACY);
}

#[path = "profile_factor_tests.rs"]
mod factors;

#[test]
fn live_preflight_matches_only_the_same_source_after_exclusive_cold_review() {
    let f = Fixture::new();
    let original = f.path("servers.json");
    let legacy = LegacyAccess::reserve(&original).unwrap().unwrap();
    let stamp = f.root().inspect_migration(|source| {
        assert_eq!(source, LEGACY);
        Ok(())
    }).unwrap();
    assert!(f.prepare().is_err());
    drop(legacy);
    let cancelled = f.prepare().unwrap();
    assert!(cancelled.matches_source(&stamp));
    drop(cancelled);
    f.assert_unmodified();

    fs::rename(&original, f.path("replaced")).unwrap();
    let mut fresh = fs::OpenOptions::new()
        .create_new(true).write(true).mode(0o600).open(&original).unwrap();
    fresh.write_all(LEGACY).unwrap();
    drop(fresh);
    assert!(!f.prepare().unwrap().matches_source(&stamp));
    f.assert_unmodified();
}
