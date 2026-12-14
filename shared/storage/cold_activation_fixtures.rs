//! End-to-end cold activation only within a test-owned TempDir. The backend
//! publishes by descriptor; this fixture is not a production cutover entry.

use super::{prepare_credential_free_settings, PortableBackup};
use launcher_core::vault::{
    profile::{ProfileLease, ProfileTransitionIntent, ProfileTransitionLease},
    read_legacy, Vault,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    time::{Duration, UNIX_EPOCH},
};
use zeroize::Zeroizing;

const VALID: &[u8] =
    br#"{ "servers": [], "ssh_hosts": [], "theme": "gtk4", "future": {"keep":[1,null]} }"#;
const INVALID: &[u8] = br#"{"servers":[],"ssh_hosts":[],"theme":"not-a-runtime-theme"}"#;
const PHRASE: &str = "disposable cold activation fixture";
const WRONG: &str = "intentionally incorrect fixture factor";

struct Fixture {
    root: tempfile::TempDir,
    trusted_root: File,
}

enum FixtureRead {
    Legacy(Zeroizing<Vec<u8>>),
    Active(Zeroizing<Vec<u8>>),
}

impl Fixture {
    fn new(source: &[u8]) -> Self {
        let root = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let trusted_root = File::open(root.path()).unwrap();
        let fixture = Self { root, trusted_root };
        fs::DirBuilder::new()
            .mode(0o700)
            .create(fixture.profile())
            .unwrap();
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(fixture.legacy())
            .unwrap()
            .write_all(source)
            .unwrap();
        fixture
    }

    fn profile(&self) -> PathBuf {
        self.root.path().join("server-launcher")
    }

    fn legacy(&self) -> PathBuf {
        self.profile().join("servers.json")
    }

    fn stage(&self) -> PathBuf {
        self.profile().join(".launcher-vault")
    }

    fn active(&self) -> PathBuf {
        self.stage().join("settings.slvault")
    }

    fn marker(&self) -> PathBuf {
        self.stage().join("active.v1")
    }

    fn open_root(&self) -> io::Result<File> {
        // Independently opened descriptions must actually contend. Only this
        // TempDir's own inode is accepted, never a path supplied by a caller.
        let current = File::open(self.root.path())?;
        let expected = self.trusted_root.metadata()?;
        let actual = current.metadata()?;
        if !actual.is_dir()
            || actual.mode() & 0o7777 != 0o700
            || (actual.dev(), actual.ino(), actual.uid())
                != (expected.dev(), expected.ino(), expected.uid())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "fixture root changed",
            ));
        }
        Ok(current)
    }

    fn reserve(&self) -> io::Result<(File, ProfileTransitionLease)> {
        let root = self.open_root()?;
        root.try_lock().map_err(io::Error::from)?;
        let transition =
            ProfileTransitionLease::try_acquire(&root, ProfileTransitionIntent::ReserveActivation)?;
        Ok((root, transition))
    }

    fn promote_fixture(&self, create_factor: &str, reopen_factor: &str) -> Result<(), String> {
        let (root, transition) = self.reserve().map_err(|err| err.to_string())?;
        let source = transition
            .pin_legacy_source(&root)
            .map_err(|err| err.to_string())?;
        let candidate = prepare_credential_free_settings(source.bytes())?;
        let profile = File::open(self.profile()).map_err(|err| err.to_string())?;
        source
            .stage_activation(&root, create_factor, prepare_credential_free_settings)?
            .publish(&root, reopen_factor)?;
        drop(source);

        let active = transition.promote(&root).map_err(|err| err.to_string())?;
        if active.read_with_password(&profile, reopen_factor)? != candidate {
            return Err("active fixture descriptor did not match admission".into());
        }
        Ok(())
    }

    fn fixture_start(&self, password: &str) -> Result<FixtureRead, String> {
        let root = self.open_root().map_err(|err| err.to_string())?;
        root.try_lock_shared()
            .map_err(|err| io::Error::from(err).to_string())?;
        match ProfileTransitionLease::try_acquire(&root, ProfileTransitionIntent::SharedLegacy) {
            Ok(_legacy) => read_legacy(&self.legacy()).map(FixtureRead::Legacy),
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                // Existing, malformed or incomplete active layout is never a
                // reason to try legacy. The strict active open may refuse it.
                let profile = File::open(self.profile()).map_err(|err| err.to_string())?;
                let lease = ProfileLease::try_acquire(&profile).map_err(|err| err.to_string())?;
                let data = lease.read_with_password(&profile, password)?;
                PortableBackup::from_bytes(&data)?;
                Ok(FixtureRead::Active(data))
            }
            Err(err) => Err(err.to_string()),
        }
    }
}

#[test]
fn contention_retries_cleanly_then_authenticates_across_fresh_restart() {
    let fixture = Fixture::new(VALID);
    let competitor = fixture.open_root().unwrap();
    competitor.try_lock_shared().unwrap();
    assert!(matches!(fixture.reserve(), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
    assert!(!fixture.stage().exists());
    assert!(
        matches!(fixture.fixture_start(WRONG), Ok(FixtureRead::Legacy(bytes)) if *bytes == VALID)
    );
    drop(competitor);

    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    assert_eq!(fs::metadata(fixture.marker()).unwrap().len(), 0);
    assert!(fixture.fixture_start(WRONG).is_err());
    let expected = prepare_credential_free_settings(VALID).unwrap();
    assert!(
        matches!(fixture.fixture_start(PHRASE), Ok(FixtureRead::Active(bytes)) if bytes == expected)
    );
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn refused_real_admission_leaves_legacy_bytes_and_no_publication() {
    let fixture = Fixture::new(INVALID);
    assert_eq!(
        fixture.promote_fixture(PHRASE, PHRASE).unwrap_err(),
        super::admission::RUNTIME_CHANGE,
    );
    assert!(!fixture.stage().exists());
    assert_eq!(fs::read(fixture.legacy()).unwrap(), INVALID);
    assert!(
        matches!(fixture.fixture_start(PHRASE), Ok(FixtureRead::Legacy(bytes)) if *bytes == INVALID)
    );
}

#[test]
fn failed_fresh_unlock_keeps_orphan_blocked_and_never_reads_legacy() {
    let fixture = Fixture::new(VALID);
    assert_eq!(
        fixture.promote_fixture(PHRASE, WRONG).unwrap_err(),
        "Could not unlock this vault."
    );
    assert!(fixture.active().is_file());
    assert!(!fixture.marker().exists());
    // A genuine encrypted stage was written; the failure was the independent
    // authentication, not a fake callback or failed initial seal.
    let staged = Vault::open(&fixture.active())
        .unwrap()
        .unlock(PHRASE)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(staged, prepare_credential_free_settings(VALID).unwrap());
    assert!(matches!(fixture.reserve(), Err(error) if error.kind() == io::ErrorKind::InvalidData));
    assert!(fixture.fixture_start(WRONG).is_err());
    assert!(fixture.fixture_start(PHRASE).is_err());
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn source_pin_requires_reserve_and_rejects_a_changed_generation_without_a_write() {
    let fixture = Fixture::new(VALID);
    let root = fixture.open_root().unwrap();
    root.try_lock_shared().unwrap();
    let shared =
        ProfileTransitionLease::try_acquire(&root, ProfileTransitionIntent::SharedLegacy).unwrap();
    assert!(
        matches!(shared.pin_legacy_source(&root), Err(error) if error.kind() == io::ErrorKind::InvalidData)
    );
    drop(shared);
    drop(root);

    let (root, reserve) = fixture.reserve().unwrap();
    let source = reserve.pin_legacy_source(&root).unwrap();
    assert_eq!(source.bytes(), VALID);
    source.recheck(&root).unwrap();
    // Change only test-file metadata. Do not truncate, replace or delete
    // the fixture's legacy data, even to stage a failure.
    File::open(fixture.legacy())
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1)))
        .unwrap();
    assert!(
        matches!(source.recheck(&root), Err(error) if error.kind() == io::ErrorKind::InvalidData)
    );
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
    assert!(!fixture.stage().exists());
}

#[test]
fn existing_marker_is_not_clobbered_or_accepted_from_the_same_reservation() {
    let fixture = Fixture::new(VALID);
    let (root, transition) = fixture.reserve().unwrap();
    let source = transition.pin_legacy_source(&root).unwrap();
    let pending = source
        .stage_activation(&root, PHRASE, prepare_credential_free_settings)
        .unwrap();
    assert!(!fixture.marker().exists());
    // A conflicting empty marker is physically present. A successful fresh
    // unlock must still not claim ownership of it or allow old-handle promote.
    let marker = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(fixture.marker())
        .unwrap();
    marker.sync_all().unwrap();
    let inode = marker.metadata().unwrap().ino();
    assert!(pending.publish(&root, PHRASE).is_err());
    assert_eq!(fs::metadata(fixture.marker()).unwrap().ino(), inode);
    assert_eq!(fs::metadata(fixture.marker()).unwrap().len(), 0);
    drop(source);
    assert!(transition.promote(&root).is_err());
    drop(root);

    assert!(fixture.fixture_start(WRONG).is_err());
    let expected = prepare_credential_free_settings(VALID).unwrap();
    assert!(
        matches!(fixture.fixture_start(PHRASE), Ok(FixtureRead::Active(bytes)) if bytes == expected)
    );
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn a_changed_staged_generation_is_not_published_or_replaced() {
    let fixture = Fixture::new(VALID);
    let (root, transition) = fixture.reserve().unwrap();
    let source = transition.pin_legacy_source(&root).unwrap();
    let pending = source
        .stage_activation(&root, PHRASE, prepare_credential_free_settings)
        .unwrap();
    let encrypted = fs::read(fixture.active()).unwrap();
    File::open(fixture.active())
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1)))
        .unwrap();

    assert!(pending.publish(&root, PHRASE).is_err());
    assert!(!fixture.marker().exists());
    assert_eq!(fs::read(fixture.active()).unwrap(), encrypted);
    drop(source);
    assert!(transition.promote(&root).is_err());
    drop(root);
    assert!(fixture.fixture_start(PHRASE).is_err());
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn a_changed_source_after_staging_leaves_the_orphan_unpublished() {
    let fixture = Fixture::new(VALID);
    let (root, transition) = fixture.reserve().unwrap();
    let source = transition.pin_legacy_source(&root).unwrap();
    let pending = source
        .stage_activation(&root, PHRASE, prepare_credential_free_settings)
        .unwrap();
    let before = fs::read(fixture.active()).unwrap();
    File::open(fixture.legacy())
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1)))
        .unwrap();

    assert!(pending.publish(&root, PHRASE).is_err());
    assert!(!fixture.marker().exists());
    assert_eq!(fs::read(fixture.active()).unwrap(), before);
    drop(source);
    assert!(transition.promote(&root).is_err());
    drop(root);
    assert!(fixture.fixture_start(PHRASE).is_err());
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}
