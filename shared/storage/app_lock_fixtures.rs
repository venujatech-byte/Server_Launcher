//! Runs real local pipe/worker receipts and actual typed encrypted reopen.
use super::*;
use crate::app::storage_backup::prepare_credential_free_settings;
use launcher_core::vault::profile::{
    ConfigRootResolution, ProfileTransitionIntent, ProfileTransitionLease,
};
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
};

const PASSWORD: &str = "synthetic lock credential only";
const LEGACY: &[u8] = br#"{"servers":[],"ssh_hosts":[],"theme":"dark"}"#;

struct Fixture {
    directory: tempfile::TempDir,
    before: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let profile = directory.path().join("server-launcher");
        DirBuilder::new().mode(0o700).create(&profile).unwrap();
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(profile.join("servers.json"))
            .unwrap()
            .write_all(LEGACY)
            .unwrap();
        let root = File::open(directory.path()).unwrap();
        root.try_lock().unwrap();
        let pending =
            ProfileTransitionLease::try_acquire(&root, ProfileTransitionIntent::ReserveActivation)
                .unwrap();
        pending
            .pin_legacy_source(&root)
            .unwrap()
            .stage_activation(&root, PASSWORD, prepare_credential_free_settings)
            .unwrap()
            .publish(&root, PASSWORD)
            .unwrap();
        pending.promote(&root).unwrap();
        let before = fs::read(profile.join(".launcher-vault/settings.slvault")).unwrap();
        Self { directory, before }
    }

    fn root(&self) -> ConfigRoot {
        let ConfigRootResolution::Resolved(root) =
            ConfigRoot::resolve(Some(self.directory.path().as_os_str()), None).unwrap()
        else {
            panic!("expected the private fixture root")
        };
        root
    }

    fn profile(&self) -> PathBuf {
        self.directory.path().join("server-launcher")
    }

    fn externally_open(&self) -> ColdStartup {
        ColdStartup::admit(&self.root(), Some(PASSWORD))
    }

    fn assert_unchanged(&self) {
        assert_eq!(
            fs::read(self.profile().join("servers.json")).unwrap(),
            LEGACY
        );
        assert_eq!(
            fs::read(self.profile().join(".launcher-vault/settings.slvault")).unwrap(),
            self.before
        );
    }
}

fn wait_for(lock: &mut AppLock, target: Phase) {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        lock.poll(Instant::now());
        if lock.phase() == target {
            return;
        }
        assert!(
            Instant::now() < until,
            "expected {target:?}, actual {:?}",
            lock.phase()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn hold_admission_closed_until_receipts_and_fresh_authenticated_unlock() {
    let fixture = Fixture::new();
    let mut lock = AppLock::new(fixture.root(), PASSWORD).unwrap();
    assert!(matches!(fixture.externally_open(), ColdStartup::Blocked(_)));

    let workers = lock.open_workers().unwrap();
    workers.start_shells().unwrap();
    // Synthetic owned transfer worker independently observes cancellation,
    // but won't retire until the fixture grants its completion receipt.
    let (started, entered) = mpsc::channel();
    let (finish, retired) = mpsc::channel();
    workers
        .start_transfer(move |cancel, _| {
            started.send(()).unwrap();
            retired.recv_timeout(Duration::from_secs(3)).unwrap();
            assert!(cancel.load(Ordering::Acquire));
        })
        .unwrap();
    entered.recv_timeout(Duration::from_secs(1)).unwrap();

    lock.begin_lock(Instant::now());
    assert_eq!(lock.phase(), Phase::Waiting);
    assert!(lock.open_workers().is_none());
    lock.unlock(Zeroizing::new(PASSWORD.into()));
    assert_eq!(lock.phase(), Phase::Waiting);
    assert!(matches!(fixture.externally_open(), ColdStartup::Blocked(_)));
    assert!(matches!(
        &lock.state,
        Some(State::Draining { live, requested: true, .. })
            if live.workers.script.reserve().is_none()
            && live.workers.terminal.reserve().is_none()
            && live.workers.transfer.start(|_| panic!("fenced transfer ran")).is_err()
    ));
    finish.send(()).unwrap();
    wait_for(&mut lock, Phase::Locked { rejected: false });
    assert!(lock.open_workers().is_none());
    // Confirms the actual protected settings/descriptor lease is gone.
    let ColdStartup::Active(other) = fixture.externally_open() else {
        panic!("vault lease was not released")
    };
    assert_eq!(other.config().unwrap().theme.as_deref(), Some("dark"));
    drop(other);

    lock.unlock(Zeroizing::new("wrong synthetic factor".into()));
    assert!(lock.open_workers().is_none());
    wait_for(&mut lock, Phase::Locked { rejected: true });
    assert!(lock.open_workers().is_none());

    lock.unlock(Zeroizing::new(PASSWORD.into()));
    assert_eq!(lock.phase(), Phase::Unlocking);
    wait_for(&mut lock, Phase::Open);
    assert!(lock.open_workers().is_some());
    assert!(matches!(fixture.externally_open(), ColdStartup::Blocked(_)));
    fixture.assert_unchanged();
}

#[test]
fn missing_receipt_becomes_blocked_without_releasing_or_reopening() {
    let fixture = Fixture::new();
    let mut lock = AppLock::new(fixture.root(), PASSWORD).unwrap();
    // A watcher's dropped token is never treated like a completed child.
    let lost = lock.open_workers().unwrap().terminal.reserve().unwrap();
    drop(lost);
    let start = Instant::now();
    lock.begin_lock(start);
    assert_eq!(lock.phase(), Phase::Waiting);
    assert!(lock.open_workers().is_none());
    lock.poll(start + DRAIN_BUDGET);
    assert_eq!(lock.phase(), Phase::Blocked);
    lock.unlock(Zeroizing::new(PASSWORD.into()));
    assert_eq!(lock.phase(), Phase::Blocked);
    assert!(lock.open_workers().is_none());
    lock.begin_lock(start + DRAIN_BUDGET);
    assert_eq!(lock.phase(), Phase::Blocked);
    assert!(matches!(fixture.externally_open(), ColdStartup::Blocked(_)));
    fixture.assert_unchanged();
}

#[test]
fn fresh_authentication_cannot_bypass_an_independent_protected_lease() {
    let fixture = Fixture::new();
    let mut lock = AppLock::new(fixture.root(), PASSWORD).unwrap();
    lock.begin_lock(Instant::now());
    assert_eq!(lock.phase(), Phase::Locked { rejected: false });
    let ColdStartup::Active(other) = fixture.externally_open() else {
        panic!("expected a fresh session")
    };

    lock.unlock(Zeroizing::new(PASSWORD.into()));
    wait_for(&mut lock, Phase::Locked { rejected: true });
    assert!(lock.open_workers().is_none());
    drop(other);

    lock.unlock(Zeroizing::new(PASSWORD.into()));
    wait_for(&mut lock, Phase::Open);
    fixture.assert_unchanged();
}
