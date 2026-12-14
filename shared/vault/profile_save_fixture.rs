use super::{exchange, PENDING};
use crate::vault::profile::{ColdProfile, ProfileTransitionIntent, ProfileTransitionLease};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
};
use zeroize::Zeroizing;

#[test]
fn an_authentic_but_different_inode_after_exchange_is_not_adopted_or_cleaned() {
    const PASSWORD: &str = "synthetic acknowledgment test factor";
    let fixture = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let profile = fixture.path().join("server-launcher");
    fs::DirBuilder::new().mode(0o700).create(&profile).unwrap();
    let source = profile.join("servers.json");
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&source)
        .unwrap()
        .write_all(b"synthetic source")
        .unwrap();
    let trusted = File::open(fixture.path()).unwrap();
    let root = File::open(fixture.path()).unwrap();
    root.try_lock().unwrap();
    let reserve =
        ProfileTransitionLease::try_acquire(&root, ProfileTransitionIntent::ReserveActivation)
            .unwrap();
    let pin = reserve.pin_legacy_source(&root).unwrap();
    pin.stage_activation(&root, PASSWORD, |_| Ok(Zeroizing::new(b"first".to_vec())))
        .unwrap()
        .publish(&root, PASSWORD)
        .unwrap();
    drop(pin);
    drop(reserve.promote(&root).unwrap());
    drop(root);

    let open = || {
        let current = File::open(fixture.path()).unwrap();
        let ColdProfile::Protected(lease) = ColdProfile::open(&trusted, current).unwrap() else {
            panic!("fixture must be protected");
        };
        lease.unlock(PASSWORD).unwrap()
    };
    let (session, original) = open();
    assert_eq!(original.as_slice(), b"first");
    let staged = session.stage(b"second").unwrap();
    session.verify_current().unwrap();
    let directory = profile.join(".launcher-vault");
    let live = directory.join("settings.slvault");
    let pending = directory.join(PENDING.to_str().unwrap());
    let preserved = directory.join("fixture-owned-copy.slvault");
    let before = fs::read(&live).unwrap();
    exchange(&staged.directory).unwrap();
    assert_eq!(fs::read(&pending).unwrap(), before);

    // Real post-exchange fixture substitution: preserve the new authentic
    // inode and install its identical bytes under a different inode. This
    // tests acknowledgment, not a simulated fsync or filesystem crash.
    fs::rename(&live, &preserved).unwrap();
    fs::copy(&preserved, &live).unwrap();
    let actual = fs::metadata(&live).unwrap().ino();
    assert_ne!(actual, fs::metadata(&preserved).unwrap().ino());
    assert!(session.acknowledge(staged).is_err());
    assert_eq!(fs::metadata(&live).unwrap().ino(), actual);
    assert_eq!(fs::read(&pending).unwrap(), before);
    assert_eq!(fs::read(&source).unwrap(), b"synthetic source");

    // Only a fresh protected authentication yields readable settings, and
    // pending evidence prevents another save even once that open succeeds.
    let (fresh, data) = open();
    assert_eq!(data.as_slice(), b"second");
    assert!(fresh.save(b"third").is_err());
    assert_eq!(fs::read(&pending).unwrap(), before);
}
