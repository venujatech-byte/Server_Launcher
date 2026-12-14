use super::{Intent, TransitionFixture};
use crate::vault::profile::lease::{Layout, ProfileLease};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::{self, Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

const PREFIX: &str = "sl-profile-first-activation-";
const LIMIT: Duration = Duration::from_secs(5);

struct Fixture {
    temp: tempfile::TempDir,
    config_home: File,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::Builder::new()
            .prefix(PREFIX)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let config_home = File::open(temp.path()).unwrap();
        let fixture = Self { temp, config_home };
        private_dir(&fixture.profile());
        private_file(
            &fixture.profile().join("servers.json"),
            b"synthetic original",
        );
        fixture
    }

    fn profile(&self) -> PathBuf {
        self.temp.path().join("server-launcher")
    }

    fn admit(&self, intent: Intent) -> io::Result<TransitionFixture> {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            match TransitionFixture::admit(&self.config_home, intent) {
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    // A concurrent fixture process can briefly inherit an unrelated
                    // descriptor before exec closes it. Do not mistake this for denial.
                    thread::sleep(Duration::from_millis(5));
                }
                outcome => return outcome,
            }
        }
    }

    fn deny_inactive_modes(&self) {
        for intent in [Intent::LegacyWrite, Intent::FirstActivation] {
            assert!(matches!(self.admit(intent), Err(error)
                if error.kind() != io::ErrorKind::WouldBlock));
        }
    }

    fn compete(&self, intent: Intent) {
        assert!(
            matches!(TransitionFixture::admit(&self.config_home, intent), Err(error)
            if error.kind() == io::ErrorKind::WouldBlock)
        );
    }
}

fn private_dir(path: &Path) {
    fs::DirBuilder::new().mode(0o700).create(path).unwrap();
}

fn private_file(path: &Path, bytes: &[u8]) {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + LIMIT;
    loop {
        if let Some(result) = check() {
            return result;
        }
        assert!(
            Instant::now() < deadline,
            "disposable writer did not reach its handshake"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

struct Writer(Child);

impl Writer {
    fn launch(fixture: &Fixture, role: &str) -> Self {
        let entry = module_path!().split_once("::").unwrap().1;
        Self(
            Command::new(env::current_exe().unwrap())
                .env_clear()
                .env("SL_PROFILE_TRANSITION_FIXTURE_ROOT", fixture.temp.path())
                .env("SL_PROFILE_TRANSITION_FIXTURE_ROLE", role)
                .args(["--ignored", "--exact", &format!("{entry}::writer_fixture")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    fn wait(&mut self) -> ExitStatus {
        wait_for(|| self.0.try_wait().unwrap())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
#[ignore = "isolated cooperative writer subprocess entry"]
fn writer_fixture() {
    let Some(root) = env::var_os("SL_PROFILE_TRANSITION_FIXTURE_ROOT") else {
        return;
    };
    let root = PathBuf::from(root);
    assert!(root
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with(PREFIX));
    let role = env::var("SL_PROFILE_TRANSITION_FIXTURE_ROLE").unwrap();
    assert!(matches!(role.as_str(), "writer-1" | "writer-2"));
    let config_home = File::open(&root).unwrap();
    let gate = TransitionFixture::admit(&config_home, Intent::LegacyWrite).unwrap();
    private_file(&root.join(format!("{role}-holding")), b"");
    wait_for(|| root.join(format!("{role}-finish")).is_file().then_some(()));
    gate.recheck(&config_home).unwrap();

    // Stand-in for a real writer's atomic save. It only mutates this test-created
    // fake configuration. Both held leases cover the final replacement.
    let profile = root.join("server-launcher");
    let mut staged = tempfile::NamedTempFile::new_in(&profile).unwrap();
    staged.write_all(role.as_bytes()).unwrap();
    staged.persist(profile.join("servers.json")).unwrap();
    // No Rust destructor or explicit unlock: exercise kernel release on exit.
    process::exit(0);
}

#[test]
fn exclusive_activation_waits_for_both_real_shared_writer_processes() {
    let fixture = Fixture::new();
    let mut first = Writer::launch(&fixture, "writer-1");
    let mut second = Writer::launch(&fixture, "writer-2");
    for role in ["writer-1", "writer-2"] {
        wait_for(|| {
            fixture
                .temp
                .path()
                .join(format!("{role}-holding"))
                .is_file()
                .then_some(())
        });
    }

    assert!(first.0.try_wait().unwrap().is_none() && second.0.try_wait().unwrap().is_none());
    fixture.compete(Intent::FirstActivation);
    private_file(&fixture.temp.path().join("writer-1-finish"), b"");
    assert!(first.wait().success());
    assert_eq!(
        fs::read(fixture.profile().join("servers.json")).unwrap(),
        b"writer-1"
    );
    assert!(second.0.try_wait().unwrap().is_none());
    fixture.compete(Intent::FirstActivation);

    private_file(&fixture.temp.path().join("writer-2-finish"), b"");
    assert!(second.wait().success());
    let activate = fixture.admit(Intent::FirstActivation).unwrap();
    activate.recheck(&fixture.config_home).unwrap();
    assert_eq!(
        fs::read(fixture.profile().join("servers.json")).unwrap(),
        b"writer-2"
    );
    fixture.compete(Intent::LegacyWrite);
    fixture.compete(Intent::FirstActivation);
}

#[test]
fn incomplete_complete_or_linked_vault_never_admits_a_legacy_writer_or_first_activation() {
    let fixture = Fixture::new();
    let vault = fixture.profile().join(".launcher-vault");
    symlink("missing target", &vault).unwrap();
    fixture.deny_inactive_modes();

    fs::remove_file(&vault).unwrap();
    private_dir(&vault);
    fixture.deny_inactive_modes();
    private_file(&vault.join("settings.slvault"), b"synthetic layout bytes");
    fixture.deny_inactive_modes();
    symlink("missing marker target", vault.join("active.v1")).unwrap();
    fixture.deny_inactive_modes();
    fs::remove_file(vault.join("active.v1")).unwrap();
    private_file(&vault.join("active.v1"), b"");
    fixture.deny_inactive_modes();
}

#[test]
fn cooperating_active_reader_contends_through_same_descriptor_handoff() {
    let fixture = Fixture::new();
    let gate = fixture.admit(Intent::FirstActivation).unwrap();
    let current = TransitionFixture::open_profile(&fixture.config_home).unwrap();
    let original_fd = gate.profile.as_raw_fd();
    // SAFETY: F_GETFD takes no third argument; the descriptor is owned by gate.
    let flags = unsafe { libc::fcntl(original_fd, libc::F_GETFD) };
    assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);

    let vault = fixture.profile().join(".launcher-vault");
    private_dir(&vault);
    private_file(&vault.join("settings.slvault"), b"synthetic layout bytes");
    private_file(&vault.join("active.v1"), b"");
    gate.recheck(&fixture.config_home).unwrap();

    fixture.compete(Intent::LegacyWrite);
    assert!(matches!(ProfileLease::try_acquire(&current), Err(error)
        if error.kind() == io::ErrorKind::WouldBlock));

    // Only the test can assemble this active guard. Move the very same
    // descriptor: never release/reacquire and never duplicate the lock.
    let active = ProfileLease {
        layout: Layout::open(&gate.profile).unwrap(),
        directory: gate.profile,
    };
    assert_eq!(active.directory.as_raw_fd(), original_fd);
    active.recheck(&current).unwrap();
    assert!(matches!(ProfileLease::try_acquire(&current), Err(error)
        if error.kind() == io::ErrorKind::WouldBlock));
    drop(active);

    let deadline = Instant::now() + Duration::from_secs(1);
    let successor = loop {
        match ProfileLease::try_acquire(&current) {
            Ok(active) => break active,
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(5))
            }
            Err(error) => panic!("active lease successor did not acquire: {error}"),
        }
    };
    successor.recheck(&current).unwrap();
    drop(successor);
    fixture.deny_inactive_modes();
}

#[test]
fn profile_identity_recheck_detects_replacement_and_aliases_without_creating_missing_paths() {
    let fixture = Fixture::new();
    let original = fixture.profile();
    let gate = fixture.admit(Intent::FirstActivation).unwrap();
    gate.recheck(&fixture.config_home).unwrap();
    let moved = fixture.temp.path().join("moved");
    fs::rename(&original, &moved).unwrap();
    assert!(gate.recheck(&fixture.config_home).is_err());
    assert_eq!(
        fixture.admit(Intent::LegacyWrite).err().unwrap().kind(),
        io::ErrorKind::NotFound
    );
    assert!(!original.exists());

    symlink(&moved, &original).unwrap();
    fixture.deny_inactive_modes();
    assert!(gate.recheck(&fixture.config_home).is_err());
    fs::remove_file(&original).unwrap();
    private_dir(&original);
    private_file(&original.join("servers.json"), b"synthetic replacement");
    assert!(gate.recheck(&fixture.config_home).is_err());
    // Different profile inodes have independent locks; a fresh trusted
    // admission is possible, but it cannot validate the old guard.
    fixture.admit(Intent::FirstActivation).unwrap();
    assert!(gate.recheck(&fixture.config_home).is_err());
}

#[test]
fn unsafe_profile_or_canonical_legacy_source_fails_closed() {
    let fixture = Fixture::new();
    let profile = fixture.profile();
    let source = profile.join("servers.json");
    fs::set_permissions(&profile, fs::Permissions::from_mode(0o755)).unwrap();
    fixture.deny_inactive_modes();
    fs::set_permissions(&profile, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o644)).unwrap();
    fixture.deny_inactive_modes();
    fs::remove_file(&source).unwrap();

    fixture.admit(Intent::LegacyWrite).unwrap();
    assert!(!source.exists());
    assert_eq!(
        fixture.admit(Intent::FirstActivation).err().unwrap().kind(),
        io::ErrorKind::NotFound
    );
    let other = fixture.temp.path().join("independent");
    private_file(&other, b"unchanged");
    symlink(&other, &source).unwrap();
    fixture.deny_inactive_modes();
    fs::remove_file(&source).unwrap();
    fs::hard_link(&other, &source).unwrap();
    fixture.deny_inactive_modes();
    assert_eq!(fs::read(other).unwrap(), b"unchanged");
}
