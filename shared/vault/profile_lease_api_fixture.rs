use super::ProfileLease;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt},
    },
    path::Path,
};

fn fixture_file(path: &Path, bytes: &[u8]) {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

fn private_temp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

fn acquire_after_contention(directory: &File) -> io::Result<ProfileLease> {
    let start = std::time::Instant::now();
    loop {
        match ProfileLease::try_acquire(directory) {
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    && start.elapsed() < std::time::Duration::from_secs(1) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

fn rejects_layout(directory: &File) {
    assert!(matches!(acquire_after_contention(directory), Err(ref error)
        if error.kind() != io::ErrorKind::WouldBlock));
}

fn complete(dir: &Path) {
    let vault = dir.join(".launcher-vault");
    fs::DirBuilder::new().mode(0o700).create(&vault).unwrap();
    fixture_file(&vault.join("active.v1"), b"");
    fixture_file(
        &vault.join("settings.slvault"),
        b"layout fixture; not encrypted",
    );
}

#[test]
fn competing_acquisitions_use_independent_descriptions_and_create_no_files() {
    let fixture = private_temp();
    complete(fixture.path());
    let directory = File::open(fixture.path()).unwrap();
    let first = ProfileLease::try_acquire(&directory).unwrap();
    first.recheck(&directory).unwrap();
    // Calling again with the very same input FD must still contend.
    assert!(
        matches!(ProfileLease::try_acquire(&directory), Err(ref error)
        if error.kind() == io::ErrorKind::WouldBlock)
    );

    for file in [
        &first.directory,
        &first.layout.vault,
        &first.layout.marker,
        &first.layout.data,
    ] {
        // SAFETY: F_GETFD has no additional argument and each descriptor is owned.
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
        assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);
    }
    drop(first);
    acquire_after_contention(&directory).unwrap();
    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
    assert_eq!(
        fs::read_dir(fixture.path().join(".launcher-vault"))
            .unwrap()
            .count(),
        2
    );
}

#[test]
fn incomplete_unsafe_or_aliased_layouts_are_rejected() {
    let fixture = private_temp();
    let dir = fixture.path();
    let directory = File::open(dir).unwrap();
    rejects_layout(&directory);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);

    let vault = dir.join(".launcher-vault");
    fs::DirBuilder::new().mode(0o700).create(&vault).unwrap();
    fixture_file(&vault.join("active.v1"), b"");
    rejects_layout(&directory);

    let data = vault.join("settings.slvault");
    let other = dir.join("fixture-data");
    fixture_file(&other, b"do not modify");
    symlink(&other, &data).unwrap();
    rejects_layout(&directory);
    fs::remove_file(&data).unwrap();
    fs::hard_link(&other, &data).unwrap();
    rejects_layout(&directory);
    fs::remove_file(&data).unwrap();
    assert_eq!(fs::read(other).unwrap(), b"do not modify");
    fixture_file(&data, b"fixture");
    acquire_after_contention(&directory).unwrap();

    fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    rejects_layout(&directory);
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o644)).unwrap();
    rejects_layout(&directory);
    assert!(ProfileLease::try_acquire(&File::open(&data).unwrap()).is_err());
    fs::set_permissions(&data, fs::Permissions::from_mode(0o600)).unwrap();
    let moved = dir.join("moved-vault");
    fs::rename(&vault, &moved).unwrap();
    symlink(&moved, &vault).unwrap();
    rejects_layout(&directory);
}

#[test]
fn recheck_rejects_an_atomically_replaced_entry_and_a_different_profile_inode() {
    let fixture = private_temp();
    let path = fixture.path().join("private");
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    complete(&path);
    let directory = File::open(&path).unwrap();
    let lease = ProfileLease::try_acquire(&directory).unwrap();
    let vault = path.join(".launcher-vault");
    let replacement = vault.join("replacement");
    fixture_file(&replacement, b"replacement fixture");
    fs::rename(&replacement, vault.join("settings.slvault")).unwrap();
    assert!(lease.recheck(&directory).is_err());
    drop(lease);

    let lease = acquire_after_contention(&directory).unwrap();
    fs::rename(&path, fixture.path().join("moved")).unwrap();
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    complete(&path);
    let current = File::open(&path).unwrap();
    assert!(lease.recheck(&current).is_err());
    lease.recheck(&directory).unwrap(); // still the same pinned, moved directory object
}
