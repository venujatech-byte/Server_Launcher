use super::{ProfileTransitionIntent as Intent, ProfileTransitionLease};
use crate::vault::profile::ProfileLease;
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
        let fixture = Self::empty();
        private_dir(&fixture.profile());
        private_file(
            &fixture.profile().join("servers.json"),
            b"synthetic original",
        );
        fixture
    }

    fn empty() -> Self {
        let temp = tempfile::Builder::new()
            .prefix(PREFIX)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let config_home = File::open(temp.path()).unwrap();
        Self { temp, config_home }
    }

    fn profile(&self) -> PathBuf {
        self.temp.path().join("server-launcher")
    }

    fn admit(&self, intent: Intent) -> io::Result<ProfileTransitionLease> {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            match ProfileTransitionLease::try_acquire(&self.config_home, intent) {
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
        for intent in [Intent::SharedLegacy, Intent::ReserveActivation] {
            assert!(matches!(self.admit(intent), Err(error)
                if error.kind() != io::ErrorKind::WouldBlock));
        }
    }

    fn compete(&self, intent: Intent) {
        assert!(
            matches!(ProfileTransitionLease::try_acquire(&self.config_home, intent), Err(error)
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
    if matches!(role.as_str(), "first-1" | "first-2") {
        use crate::vault::profile::LegacyAccess;
        let path = root.join("server-launcher/servers.json");
        assert!(LegacyAccess::reserve(&path).unwrap().is_none());
        private_file(&root.join(format!("{role}-ready")), b"");
        wait_for(|| root.join("start").is_file().then_some(()));
        let _held = LegacyAccess::for_save(&path).unwrap();
        let mut stage = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
        stage.write_all(role.as_bytes()).unwrap();
        stage.persist(&path).unwrap();
        private_file(&root.join(format!("{role}-saved")), b"");
        wait_for(|| root.join(format!("{role}-finish")).is_file().then_some(()));
        process::exit(0);
    }
    assert!(matches!(role.as_str(), "writer-1" | "writer-2"));
    let config_home = File::open(&root).unwrap();
    let gate = ProfileTransitionLease::try_acquire(&config_home, Intent::SharedLegacy).unwrap();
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
fn simultaneous_first_run_saves_keep_activation_out_until_both_apps_exit() {
    let fixture = Fixture::empty();
    let root = fixture.temp.path();
    let mut first = Writer::launch(&fixture, "first-1");
    let mut second = Writer::launch(&fixture, "first-2");
    let both = |phase: &str| {
        wait_for(|| (1..=2).all(|n| root.join(format!("first-{n}-{phase}")).is_file()).then_some(()))
    };
    both("ready");
    assert!(!fixture.profile().exists());
    private_file(&root.join("start"), b"");
    both("saved");
    assert_eq!(fs::metadata(fixture.profile()).unwrap().permissions().mode() & 0o777, 0o700);
    fixture.compete(Intent::ReserveActivation);
    private_file(&root.join("first-1-finish"), b"");
    assert!(first.wait().success());
    fixture.compete(Intent::ReserveActivation);
    private_file(&root.join("first-2-finish"), b"");
    assert!(second.wait().success());
    fixture.admit(Intent::ReserveActivation).unwrap();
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
    fixture.compete(Intent::ReserveActivation);
    private_file(&fixture.temp.path().join("writer-1-finish"), b"");
    assert!(first.wait().success());
    assert_eq!(
        fs::read(fixture.profile().join("servers.json")).unwrap(),
        b"writer-1"
    );
    assert!(second.0.try_wait().unwrap().is_none());
    fixture.compete(Intent::ReserveActivation);

    private_file(&fixture.temp.path().join("writer-2-finish"), b"");
    assert!(second.wait().success());
    let activate = fixture.admit(Intent::ReserveActivation).unwrap();
    activate.recheck(&fixture.config_home).unwrap();
    assert_eq!(
        fs::read(fixture.profile().join("servers.json")).unwrap(),
        b"writer-2"
    );
    fixture.compete(Intent::SharedLegacy);
    fixture.compete(Intent::ReserveActivation);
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

fn stage_layout(profile: &Path) {
    let vault = profile.join(".launcher-vault");
    private_dir(&vault);
    private_file(&vault.join("settings.slvault"), b"synthetic layout bytes");
    private_file(&vault.join("active.v1"), b"");
}

#[test]
fn shared_guard_cannot_promote_even_if_a_complete_layout_appears() {
    let fixture = Fixture::new();
    let shared = fixture.admit(Intent::SharedLegacy).unwrap();
    stage_layout(&fixture.profile());
    assert!(matches!(shared.promote(&fixture.config_home), Err(error)
        if error.kind() == io::ErrorKind::InvalidData));
    fixture.deny_inactive_modes();
}

#[test]
fn incomplete_promotion_drops_reservation_but_does_not_allow_legacy_writes() {
    let fixture = Fixture::new();
    let reserve = fixture.admit(Intent::ReserveActivation).unwrap();
    let vault = fixture.profile().join(".launcher-vault");
    private_dir(&vault);
    private_file(&vault.join("settings.slvault"), b"synthetic layout bytes");

    assert!(matches!(reserve.promote(&fixture.config_home), Err(error)
        if error.kind() == io::ErrorKind::NotFound));
    // InvalidData (rather than WouldBlock) proves the reservation was dropped
    // but the incomplete storage still closes both admission modes.
    for intent in [Intent::SharedLegacy, Intent::ReserveActivation] {
        assert!(matches!(fixture.admit(intent), Err(error)
            if error.kind() == io::ErrorKind::InvalidData));
    }
}

#[test]
fn reserved_profile_cannot_promote_through_a_replaced_canonical_directory() {
    let fixture = Fixture::new();
    let reserve = fixture.admit(Intent::ReserveActivation).unwrap();
    stage_layout(&fixture.profile());

    let moved = fixture.temp.path().join("moved");
    fs::rename(fixture.profile(), moved).unwrap();
    private_dir(&fixture.profile());
    stage_layout(&fixture.profile());
    assert!(matches!(reserve.promote(&fixture.config_home), Err(error)
        if error.kind() == io::ErrorKind::InvalidData));
    fixture.deny_inactive_modes();
}

#[test]
fn cooperating_active_reader_contends_through_same_descriptor_handoff() {
    let fixture = Fixture::new();
    let gate = fixture.admit(Intent::ReserveActivation).unwrap();
    let current = ProfileTransitionLease::open_profile(&fixture.config_home).unwrap();
    let original_fd = gate.profile.as_raw_fd();
    // SAFETY: F_GETFD takes no third argument; the descriptor is owned by gate.
    let flags = unsafe { libc::fcntl(original_fd, libc::F_GETFD) };
    assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);

    stage_layout(&fixture.profile());
    gate.recheck(&fixture.config_home).unwrap();

    fixture.compete(Intent::SharedLegacy);
    assert!(matches!(ProfileLease::try_acquire(&current), Err(error)
        if error.kind() == io::ErrorKind::WouldBlock));

    let active = gate.promote(&fixture.config_home).unwrap();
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
    let gate = fixture.admit(Intent::ReserveActivation).unwrap();
    gate.recheck(&fixture.config_home).unwrap();
    let moved = fixture.temp.path().join("moved");
    fs::rename(&original, &moved).unwrap();
    assert!(gate.recheck(&fixture.config_home).is_err());
    assert_eq!(
        fixture.admit(Intent::SharedLegacy).err().unwrap().kind(),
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
    fixture.admit(Intent::ReserveActivation).unwrap();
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

    fixture.admit(Intent::SharedLegacy).unwrap();
    assert!(!source.exists());
    assert_eq!(
        fixture
            .admit(Intent::ReserveActivation)
            .err()
            .unwrap()
            .kind(),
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
