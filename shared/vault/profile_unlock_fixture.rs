use super::*;
use crate::vault::{wrap, Mode, Vault, PRIMARY};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const PHRASE: &str = "synthetic fixture password";
const FIXTURE: &[u8] = b"synthetic authenticated bytes, deliberately not app configuration";

struct Fixture {
    root: tempfile::TempDir,
    data: PathBuf,
}

impl Fixture {
    fn layout() -> Self {
        let root = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let vault = root.path().join(".launcher-vault");
        fs::DirBuilder::new().mode(0o700).create(&vault).unwrap();
        write_private(&vault.join("active.v1"), b"");
        let data = vault.join("settings.slvault");
        Self { root, data }
    }

    fn encrypted() -> Self {
        let fixture = Self::layout();
        Vault::create(&fixture.data, PHRASE, FIXTURE).unwrap();
        fixture
    }

    fn acquire(&self) -> (File, ProfileLease) {
        let directory = File::open(self.root.path()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            match ProfileLease::try_acquire(&directory) {
                Ok(lease) => return (directory, lease),
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("fixture lease unavailable: {error}"),
            }
        }
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> File {
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    file.write_all(bytes).unwrap();
    file
}

#[test]
fn authenticated_bytes_only_and_no_legacy_or_auxiliary_files() {
    let fixture = Fixture::encrypted();
    let legacy = fixture.root.path().join("servers.json");
    symlink("deliberately missing legacy target", &legacy).unwrap();
    let original = fs::read(&fixture.data).unwrap();
    let (directory, lease) = fixture.acquire();

    assert!(lease
        .read_with_password(&directory, "wrong password")
        .is_err());
    assert_eq!(
        &**lease.read_with_password(&directory, PHRASE).unwrap(),
        FIXTURE
    );
    assert!(matches!(ProfileLease::try_acquire(&directory), Err(error)
        if error.kind() == io::ErrorKind::WouldBlock));
    assert_eq!(fs::read(&fixture.data).unwrap(), original);
    assert_eq!(fs::read_dir(fixture.root.path()).unwrap().count(), 2);
    assert_eq!(
        fs::read_dir(fixture.data.parent().unwrap())
            .unwrap()
            .count(),
        2
    );
    assert!(fs::symlink_metadata(legacy)
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn invalid_and_truncated_envelopes_do_not_expose_payload() {
    let fixture = Fixture::encrypted();
    let mut ciphertext = fs::read(&fixture.data).unwrap();
    let (directory, lease) = fixture.acquire();

    ciphertext[0] ^= 1;
    fs::write(&fixture.data, &ciphertext).unwrap();
    assert!(lease.read_with_password(&directory, PHRASE).is_err());
    ciphertext[0] ^= 1;
    let end = ciphertext.len() - 1;
    fs::write(&fixture.data, &ciphertext[..end]).unwrap();
    assert!(lease.read_with_password(&directory, PHRASE).is_err());
    ciphertext[end] ^= 1;
    fs::write(&fixture.data, &ciphertext).unwrap();
    assert!(lease.read_with_password(&directory, PHRASE).is_err());
}

#[test]
fn os_mode_never_enters_password_read_path() {
    let fixture = Fixture::layout();
    let mut unlocked = Vault::create(&fixture.data, PHRASE, FIXTURE).unwrap();
    let mut header = unlocked.vault.header.clone();
    let synthetic_factor = Zeroizing::new([0x22; 32]);
    header.primary = wrap(&unlocked.key, &synthetic_factor, PRIMARY).unwrap();
    header.key_mode = Mode::Os {
        reference: "synthetic fixture only".into(),
    };
    unlocked
        .commit(header, unlocked.vault.body.clone(), None)
        .unwrap();
    // The test-only OS envelope is authentic under the fixture factor; it is not just malformed.
    assert!(Vault::open(&fixture.data)
        .unwrap()
        .open_slot(&synthetic_factor, false)
        .is_ok());
    let (directory, lease) = fixture.acquire();
    assert!(lease.read_with_password(&directory, PHRASE).is_err());
}

#[test]
fn oversized_input_rejected_before_descriptor_read() {
    let fixture = Fixture::layout();
    write_private(&fixture.data, b"")
        .set_len(MAX_ENVELOPE_LEN + 1)
        .unwrap();
    let (directory, lease) = fixture.acquire();

    assert!(lease
        .read_checked::<()>(&directory, |_| panic!(
            "oversized descriptor must not be read"
        ))
        .is_err());
}

#[test]
fn descriptor_is_read_only_private_and_replaced_entry_is_rejected() {
    let fixture = Fixture::encrypted();
    let (directory, lease) = fixture.acquire();
    let replacement = fixture.data.with_extension("replacement");
    write_private(&replacement, &fs::read(&fixture.data).unwrap());

    let read = lease.read_checked(&directory, |file| {
        // SAFETY: fcntl commands F_GETFD/F_GETFL have no third argument.
        let descriptor_flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
        let status_flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
        assert!(descriptor_flags >= 0 && descriptor_flags & libc::FD_CLOEXEC != 0);
        assert!(status_flags >= 0 && status_flags & libc::O_ACCMODE == libc::O_RDONLY);
        let bytes = read_password_payload(file, PHRASE)?;
        assert_eq!(&**bytes, FIXTURE);
        fs::rename(&replacement, &fixture.data).unwrap();
        Ok(bytes)
    });
    assert!(read.is_err());
    assert!(lease
        .read_checked::<()>(&directory, |_| panic!("changed inode must not be read"))
        .is_err());
}

#[test]
fn same_inode_authenticated_generation_changed_during_read_is_rejected() {
    let fixture = Fixture::encrypted();
    let (directory, lease) = fixture.acquire();
    let original = private_file(&lease.layout.data).unwrap();
    let mut alternate = fs::read(&fixture.data).unwrap();
    *alternate.last_mut().unwrap() ^= 1;

    let read = lease.read_checked(&directory, |file| {
        let bytes = read_password_payload(file, PHRASE)?;
        assert_eq!(&**bytes, FIXTURE);
        // Deliberately bypass the advisory lock to exercise this defensive check.
        // Write different bytes to the SAME inode, at the same size.
        let mut writer = OpenOptions::new().write(true).open(&fixture.data).unwrap();
        writer.write_all(&alternate).unwrap();
        writer
            .set_times(
                fs::FileTimes::new().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1)),
            )
            .unwrap();
        same_inode(&original, &writer.metadata().unwrap()).unwrap();
        assert!(lease.recheck(&directory).is_ok());
        Ok(bytes)
    });
    assert!(read.is_err());
    assert!(lease.read_with_password(&directory, PHRASE).is_err());
}
