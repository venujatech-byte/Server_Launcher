//! End-to-end cold activation only within a test-owned TempDir. The backend
//! publishes by descriptor; this fixture is not a production cutover entry.

use super::{
    cold_startup::{ColdStartup, ColdStartupBlock, ProtectedSaveFailure, ProtectedStartup},
    prepare_credential_free_settings,
};
use crate::config::ConfigFile;
use launcher_core::vault::{
    profile::{
        ConfigRoot, ConfigRootResolution, ProfileLease, ProfileTransitionIntent, ProfileTransitionLease,
    },
    Vault,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{symlink, DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    time::{Duration, UNIX_EPOCH},
};
use zeroize::Zeroizing;

const VALID: &[u8] = br#"{
        "servers": [], "ssh_hosts": [{
            "id":"synthetic-endpoint","name":"disposable","host":"offline-fixture.invalid",
            "rdp":{"enabled":true},"vnc":{"enabled":false}
        }],
        "theme": "gtk4", "future": {"keep":[1,null]}
    }"#;
const INVALID: &[u8] = br#"{"servers":[],"ssh_hosts":[],"theme":"not-a-runtime-theme"}"#;
const PHRASE: &str = "disposable cold activation fixture";
const WRONG: &str = "intentionally incorrect fixture factor";

struct Fixture {
    root: tempfile::TempDir,
    trusted_root: File,
    resolved_root: ConfigRoot,
}

fn resolve_fixture_root(path: &std::path::Path) -> ConfigRoot {
    let ConfigRootResolution::Resolved(root) =
        ConfigRoot::resolve(Some(path.as_os_str()), None).unwrap()
    else {
        panic!("disposable canonical config root should resolve");
    };
    root
}

impl Fixture {
    fn new(source: &[u8]) -> Self {
        let root = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let trusted_root = File::open(root.path()).unwrap();
        let resolved_root = resolve_fixture_root(root.path());
        let fixture = Self { root, trusted_root, resolved_root };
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

    fn fixture_start(&self, password: Option<&str>) -> ColdStartup {
        ColdStartup::admit(&self.resolved_root, password)
    }

    fn ordinary_legacy_settings(&self) -> Result<ConfigFile, String> {
        match self.fixture_start(None) {
            ColdStartup::Inactive(_lease) => ConfigFile::try_load_from_file(&self.legacy()),
            ColdStartup::Blocked(_) | ColdStartup::Active(_) => {
                Err("Legacy settings admission was not granted.".into())
            }
        }
    }

    fn assert_active_theme(&self, password: &str) {
        let ColdStartup::Active(active) = self.fixture_start(Some(password)) else {
            panic!("fixture should yield typed protected settings");
        };
        let (config, _storage) = active.into_parts().unwrap();
        assert_eq!(config.theme.as_deref(), Some("gtk4"));
        assert_eq!(config.journal_refresh_interval, Some(0));
        assert_eq!(config.ssh_hosts[0].id, "synthetic-endpoint");
        assert!(config.ssh_hosts[0].password.is_empty());
        assert!(config.ssh_hosts[0].credential_ref.is_none());
    }
}

#[test]
fn review_protection_refuses_unknown_and_saved_auth_without_changing_legacy() {
    let unknown: &[u8] = br#"{"servers":[],"ssh_hosts":[],"format_version":99}"#;
    let duplicate: &[u8] = br#"{"servers":[],"servers":[],"ssh_hosts":[]}"#;
    let reference: &[u8] = br#"{"servers":[],"ssh_hosts":[{"credential_ref":"synthetic-only"}]}"#;
    let password: &[u8] = br#"{"servers":[],"ssh_hosts":[{"rdp":{"password":"synthetic-only"}}]}"#;
    for source in [INVALID, unknown, duplicate, reference, password] {
        let fixture = Fixture::new(source);
        let Err(reason) = super::review_protection(resolve_fixture_root(fixture.root.path())) else {
            panic!("unsupported profile received an activation capability")
        };
        assert!(!reason.contains("synthetic-only"));
        if source == password || source == reference {
            assert_eq!(reason, super::admission::SECRETS);
        }
        assert_eq!(fs::read(fixture.legacy()).unwrap(), source);
        assert_eq!(fs::read_dir(fixture.profile()).unwrap().count(), 1);
        assert!(matches!(fixture.fixture_start(None), ColdStartup::Inactive(_)));
    }
}

#[test]
fn review_protection_cancel_and_confirm_keep_legacy_and_reopen_only_after_authentication() {
    let fixture = Fixture::new(VALID);
    let review = || super::review_protection(resolve_fixture_root(fixture.root.path())).unwrap();
    let (cancel, preview) = review();
    assert_eq!(preview.ssh_hosts, 1);
    assert!(!preview.encrypted);
    assert!(fixture.ordinary_legacy_settings().is_err());
    drop(cancel);
    assert!(fixture.ordinary_legacy_settings().is_ok());
    let (pending, fresh) = review();
    assert_eq!(fresh, preview);
    pending.confirm(PHRASE).unwrap();
    assert!(fixture.ordinary_legacy_settings().is_err());
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
    let archive = fixture.stage().join("before-protection.slarchive");
    assert_eq!(Vault::open(&archive).unwrap().unlock(PHRASE).unwrap().read().unwrap().as_slice(), VALID);
    assert!(matches!(fixture.fixture_start(Some(WRONG)), ColdStartup::Blocked(ColdStartupBlock::Authentication)));
    let opened = active_for_save(&fixture, PHRASE);
    let typed = serde_json::to_value(opened.config().unwrap()).unwrap();
    assert_eq!(typed["future"]["keep"], serde_json::json!([1, null]));
    assert_eq!(typed["ssh_hosts"][0]["id"], "synthetic-endpoint");
}

#[test]
fn cold_close_requires_exact_saved_snapshot_root_and_active_generation() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut session = active_for_save(&fixture, PHRASE);
    let root = fixture.root.path();
    let mut live = session.config().unwrap().clone();
    let before = fs::read(fixture.active()).unwrap();
    assert!(session.can_close(root, &live));
    assert!(!session.can_close(Fixture::new(VALID).root.path(), &live));
    live.theme = Some("dracula".to_string());
    assert!(!session.can_close(root, &live));
    assert_eq!(fs::read(fixture.active()).unwrap(), before);
    session.save(&live).unwrap();
    assert!(session.can_close(root, &live));
    live.ssh_hosts[0].password = "unsaved".to_string();
    assert!(!session.can_close(root, &live));
    live.ssh_hosts[0].password.clear();
    let pending = fixture.stage().join(".settings-save-pending");
    fs::write(&pending, b"unacknowledged").unwrap();
    assert!(!session.can_close(root, &live));
    fs::remove_file(pending).unwrap();
    assert!(session.can_close(root, &live));
    fs::write(fixture.active(), before).unwrap();
    assert!(!session.can_close(root, &live));
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn contention_retries_cleanly_then_authenticates_across_fresh_restart() {
    let fixture = Fixture::new(VALID);
    let competitor = fixture.open_root().unwrap();
    competitor.try_lock_shared().unwrap();
    assert!(matches!(fixture.reserve(), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
    assert!(!fixture.stage().exists());
    assert_eq!(
        fixture.ordinary_legacy_settings().unwrap().theme.as_deref(),
        Some("gtk4")
    );
    drop(competitor);

    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    assert_eq!(fs::metadata(fixture.marker()).unwrap().len(), 0);
    assert!(matches!(
        fixture.fixture_start(Some(WRONG)),
        ColdStartup::Blocked(ColdStartupBlock::Authentication)
    ));
    assert!(matches!(
        fixture.fixture_start(None),
        ColdStartup::Blocked(ColdStartupBlock::UnlockRequired)
    ));
    let launcher_core::vault::profile::ColdProfile::Protected(helper) =
        fixture.resolved_root.cold_profile().unwrap()
    else {
        panic!("ambient helper must not be granted the legacy route");
    };
    drop(helper);
    fixture.assert_active_theme(PHRASE);
    let aliases = tempfile::tempdir().unwrap();
    let alias = aliases.path().join("aliased-active-fixture");
    symlink(fixture.root.path(), &alias).unwrap();
    assert!(ConfigRoot::resolve(Some(alias.as_os_str()), None).is_err());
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
    assert_eq!(
        fixture.ordinary_legacy_settings().unwrap().theme.as_deref(),
        Some("not-a-runtime-theme"),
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
    assert!(matches!(
        fixture.fixture_start(Some(WRONG)),
        ColdStartup::Blocked(ColdStartupBlock::Storage)
    ));
    assert!(matches!(
        fixture.fixture_start(Some(PHRASE)),
        ColdStartup::Blocked(ColdStartupBlock::Storage)
    ));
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

    assert!(matches!(
        fixture.fixture_start(Some(WRONG)),
        ColdStartup::Blocked(ColdStartupBlock::Authentication)
    ));
    assert!(matches!(
        fixture.fixture_start(None),
        ColdStartup::Blocked(ColdStartupBlock::UnlockRequired)
    ));
    fixture.assert_active_theme(PHRASE);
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
    assert!(matches!(
        fixture.fixture_start(Some(PHRASE)),
        ColdStartup::Blocked(ColdStartupBlock::Storage)
    ));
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
    assert!(matches!(
        fixture.fixture_start(Some(PHRASE)),
        ColdStartup::Blocked(ColdStartupBlock::Storage)
    ));
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn protected_dto_keeps_both_leases_and_refuses_a_genuine_previous_factor() {
    const NEW: &str = "new disposable cold startup factor";
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut synthetic = Vault::open(&fixture.active())
        .unwrap()
        .unlock(PHRASE)
        .unwrap();
    synthetic.rewrap(NEW).unwrap();
    drop(synthetic);

    assert!(matches!(
        fixture.fixture_start(Some(PHRASE)),
        ColdStartup::Blocked(ColdStartupBlock::Authentication)
    ));
    let ColdStartup::Active(active) = fixture.fixture_start(Some(NEW)) else {
        panic!("new factor should unlock the rewrapped fixture");
    };
    let (config, storage) = active.into_parts().unwrap();
    assert_eq!(config.theme.as_deref(), Some("gtk4"));
    assert!(matches!(fixture.reserve(), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
    let profile = File::open(fixture.profile()).unwrap();
    assert!(
        matches!(ProfileLease::try_acquire(&profile), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
    );
    drop(storage);
    fixture.open_root().unwrap().try_lock().unwrap();
    assert!(ProfileLease::try_acquire(&profile).is_ok());
}

#[test]
fn authenticated_but_unsupported_runtime_payload_is_blocked_distinct_from_wrong_factor() {
    let fixture = Fixture::new(VALID);
    let (root, transition) = fixture.reserve().unwrap();
    let source = transition.pin_legacy_source(&root).unwrap();
    let candidate = prepare_credential_free_settings(source.bytes()).unwrap();
    let mut foreign: serde_json::Value = serde_json::from_slice(&candidate).unwrap();
    foreign["config"]["theme"] = "not-a-runtime-theme".into();
    let foreign = Zeroizing::new(serde_json::to_vec(&foreign).unwrap());
    source
        .stage_activation(&root, PHRASE, |_| Ok(foreign))
        .unwrap()
        .publish(&root, PHRASE)
        .unwrap();
    drop(source);
    drop(transition);
    drop(root);

    assert!(matches!(
        fixture.fixture_start(Some(WRONG)),
        ColdStartup::Blocked(ColdStartupBlock::Authentication)
    ));
    assert!(matches!(
        fixture.fixture_start(Some(PHRASE)),
        ColdStartup::Blocked(ColdStartupBlock::InvalidSettings)
    ));
    assert!(fixture.ordinary_legacy_settings().is_err());
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn non_directory_protected_entries_block() {
    let fixture = Fixture::new(VALID);
    let other = Fixture::new(VALID);
    symlink("missing-vault", fixture.stage()).unwrap();
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(other.stage())
        .unwrap()
        .write_all(b"not a vault directory")
        .unwrap();
    for candidate in [fixture, other] {
        assert!(matches!(
            candidate.fixture_start(None),
            ColdStartup::Blocked(ColdStartupBlock::Storage)
        ));
        assert!(candidate.ordinary_legacy_settings().is_err());
        assert_eq!(fs::read(candidate.legacy()).unwrap(), VALID);
    }
}

#[test]
fn inactive_ordinary_legacy_validation_and_first_creation_remain_eligible() {
    let fixture = Fixture::new(b"not a legacy JSON document");
    fs::set_permissions(fixture.profile(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(
        fixture.fixture_start(None),
        ColdStartup::Inactive(_)
    ));
    assert!(fixture.ordinary_legacy_settings().is_err());
    assert!(!fixture.stage().exists());

    let empty = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let root = resolve_fixture_root(empty.path());
    assert!(matches!(
        ColdStartup::admit(&root, None),
        ColdStartup::Inactive(_)
    ));
    assert!(!empty.path().join("server-launcher").exists());
}

fn active_for_save(fixture: &Fixture, factor: &str) -> Box<ProtectedStartup> {
    let ColdStartup::Active(startup) = fixture.fixture_start(Some(factor)) else {
        panic!("fixture should admit a protected settings session");
    };
    startup
}

#[test]
fn typed_protected_writes_adopt_each_new_inode_and_fresh_reopen_keeps_changes() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut active = active_for_save(&fixture, PHRASE);
    let marker = fs::metadata(fixture.marker()).unwrap().ino();
    let mut inode = fs::metadata(fixture.active()).unwrap().ino();
    for theme in ["dark", "light"] {
        let mut candidate = active.config().unwrap().clone();
        candidate.theme = Some(theme.into());
        active.save(&candidate).unwrap();
        let next = fs::metadata(fixture.active()).unwrap().ino();
        assert_ne!(inode, next);
        inode = next;
        assert_eq!(active.config().unwrap().theme.as_deref(), Some(theme));
        assert!(!fixture.stage().join(".settings-save-pending").exists());
        assert!(
            matches!(fixture.reserve(), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
        );
    }
    assert_eq!(fs::metadata(fixture.marker()).unwrap().ino(), marker);
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
    drop(active);
    let reopened = active_for_save(&fixture, PHRASE);
    assert_eq!(reopened.config().unwrap().theme.as_deref(), Some("light"));
    let typed = serde_json::to_value(reopened.config().unwrap()).unwrap();
    assert_eq!(typed["future"]["keep"], serde_json::json!([1, null]));
    assert_eq!(
        reopened.config().unwrap().ssh_hosts[0].id,
        "synthetic-endpoint"
    );
}

#[test]
fn typed_preflight_rejects_runtime_changes_and_unserialized_password_before_staging() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut active = active_for_save(&fixture, PHRASE);
    let original = fs::read(fixture.active()).unwrap();

    let mut invalid = active.config().unwrap().clone();
    invalid.theme = Some("invalid-runtime-theme".into());
    assert!(matches!(
        active.save(&invalid),
        Err(ProtectedSaveFailure::InvalidSettings)
    ));
    let mut invalid = active.config().unwrap().clone();
    invalid.ssh_hosts[0].password = "synthetic fixture value, never stored".into();
    assert!(matches!(
        active.save(&invalid),
        Err(ProtectedSaveFailure::InvalidSettings)
    ));
    assert_eq!(fs::read(fixture.active()).unwrap(), original);
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
    assert!(!fixture.stage().join(".settings-save-pending").exists());

    let mut supported = active.config().unwrap().clone();
    supported.theme = Some("dark".into());
    active.save(&supported).unwrap();
}

#[test]
fn replaced_primary_retires_old_typed_capability_without_another_write() {
    const NEW: &str = "disposable replacement factor";
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut active = active_for_save(&fixture, PHRASE);
    let old_inode = fs::metadata(fixture.active()).unwrap().ino();
    // A deliberately separate fixture route replaces this encrypted inode.
    // A cooperating app would not perform it while the protected lease is held.
    Vault::open(&fixture.active())
        .unwrap()
        .unlock(PHRASE)
        .unwrap()
        .rewrap(NEW)
        .unwrap();
    let replacement = fs::read(fixture.active()).unwrap();
    assert_ne!(old_inode, fs::metadata(fixture.active()).unwrap().ino());
    let mut candidate = active.config().unwrap().clone();
    candidate.theme = Some("light".into());
    assert!(matches!(
        active.save(&candidate),
        Err(ProtectedSaveFailure::ReopenRequired)
    ));
    assert!(active.config().is_none());
    assert!(matches!(
        active.save(&candidate),
        Err(ProtectedSaveFailure::ReopenRequired)
    ));
    assert!(!fixture.stage().join(".settings-save-pending").exists());
    assert_eq!(fs::read(fixture.active()).unwrap(), replacement);
    assert_eq!(
        active_for_save(&fixture, NEW)
            .config()
            .unwrap()
            .theme
            .as_deref(),
        Some("gtk4")
    );
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn previously_pending_evidence_stops_saves_without_clobber_or_reenrollment() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut active = active_for_save(&fixture, PHRASE);
    let pending = fixture.stage().join(".settings-save-pending");
    let mut evidence = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&pending)
        .unwrap();
    evidence
        .write_all(b"disposable evidence for manual review")
        .unwrap();
    let expected = fs::read(fixture.active()).unwrap();
    let inode = evidence.metadata().unwrap().ino();
    let candidate = active.config().unwrap().clone();
    assert!(matches!(
        active.save(&candidate),
        Err(ProtectedSaveFailure::ReopenRequired)
    ));
    assert!(active.config().is_none());
    assert_eq!(fs::metadata(&pending).unwrap().ino(), inode);
    assert_eq!(
        fs::read(&pending).unwrap(),
        b"disposable evidence for manual review"
    );
    assert_eq!(fs::read(fixture.active()).unwrap(), expected);
    assert_eq!(
        active_for_save(&fixture, PHRASE)
            .config()
            .unwrap()
            .theme
            .as_deref(),
        Some("gtk4")
    );
}

#[test]
fn stale_same_inode_save_refuses_even_though_fresh_authentication_still_works() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut active = active_for_save(&fixture, PHRASE);
    let expected = fs::read(fixture.active()).unwrap();
    let original_inode = fs::metadata(fixture.active()).unwrap().ino();
    File::open(fixture.active())
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1)))
        .unwrap();

    let candidate = active.config().unwrap().clone();
    assert!(matches!(
        active.save(&candidate),
        Err(ProtectedSaveFailure::ReopenRequired)
    ));
    assert!(active.config().is_none());
    assert!(!fixture.stage().join(".settings-save-pending").exists());
    assert_eq!(
        fs::metadata(fixture.active()).unwrap().ino(),
        original_inode
    );
    assert_eq!(fs::read(fixture.active()).unwrap(), expected);
    assert_eq!(
        active_for_save(&fixture, PHRASE)
            .config()
            .unwrap()
            .theme
            .as_deref(),
        Some("gtk4")
    );
}

#[path = "settings_write_dispatch_fixture.rs"]
mod app_dispatch;

#[path = "protected_restore_fixtures.rs"]
mod protected_restore_fixtures;

#[path = "active_payload_fixtures.rs"]
mod active_payload_fixtures;

#[path = "protected_rdp_authority_proof_fixtures.rs"]
mod protected_rdp_authority_proof_fixtures;

#[path = "protected_rdp_broker_fixtures.rs"]
mod protected_rdp_broker_fixtures;

#[path = "protected_snapshot_fixtures.rs"]
mod protected_snapshot_fixtures;

#[path = "protected_viewer_fixtures.rs"]
mod protected_viewer_fixtures;

#[test]
fn active_key_worker_cannot_duplicate_a_session_or_bypass_normal_login() {
    use launcher_core::vault::KeyChangeError;
    let fixture = Fixture::new(VALID);
    let home = fixture.root.path();
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut original = active_for_save(&fixture, PHRASE);
    let mut worker = original.take_for_key_change().unwrap();
    assert!(original.config().is_none());
    assert!(original.take_for_key_change().is_none());
    assert!(!worker.has_recovery_key());
    let proposal = worker.propose_recovery_key(home).unwrap();
    let saved = Zeroizing::new(proposal.visible_key().unwrap().to_owned());
    worker.confirm_recovery_key(home, proposal.hide(), &saved, PHRASE).unwrap();
    assert!(worker.has_recovery_key());
    assert_eq!(worker.change_password(home, WRONG, PHRASE), Err(KeyChangeError::Rejected));
    assert!(worker.config().is_some());
    assert!(fixture.ordinary_legacy_settings().is_err());
    drop(worker);
    ColdStartup::reset_password_with_recovery(&fixture.resolved_root, &saved, WRONG).unwrap();
    assert!(matches!(fixture.fixture_start(None), ColdStartup::Blocked(ColdStartupBlock::UnlockRequired)));
    assert!(matches!(fixture.fixture_start(Some(PHRASE)), ColdStartup::Blocked(ColdStartupBlock::Authentication)));
    fixture.assert_active_theme(WRONG);
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}
