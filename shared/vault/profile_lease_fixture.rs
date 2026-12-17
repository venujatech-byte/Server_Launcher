//! Linux-only evidence for an OS lifetime lease, not a production lock API.

use super::{inspect, ProfileStorage};
use std::{
    env,
    fs::{self, File, OpenOptions, TryLockError},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    process::{self, Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

const LEASE: &str = ".launcher-instance.lock";
const LIMIT: Duration = Duration::from_secs(5);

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

fn lease_file(dir: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(LEASE))
        .unwrap()
}

fn mark(dir: &Path, milestone: &str) {
    private_file(&dir.join(milestone), b"");
}

fn wait_for<T>(mut condition: impl FnMut() -> Option<T>, failure: &str) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = condition() {
            return value;
        }
        assert!(start.elapsed() < LIMIT, "{failure}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for_mark(dir: &Path, milestone: &str) {
    wait_for(|| dir.join(milestone).is_file().then_some(()), milestone);
}

fn helper(dir: &Path, role: &str) -> Command {
    let fixture = module_path!().split_once("::").unwrap().1;
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .env_clear()
        .env("SL_PROFILE_LEASE_FIXTURE_DIR", dir)
        .env("SL_PROFILE_LEASE_FIXTURE_ROLE", role)
        .args([
            "--ignored",
            "--exact",
            &format!("{fixture}::fixture_helper"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

struct Owner(Child);

impl Owner {
    fn wait(&mut self) -> ExitStatus {
        wait_for(|| self.0.try_wait().unwrap(), "fixture owner did not exit")
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
#[ignore = "subprocess entry point for the disposable profile fixture"]
fn fixture_helper() {
    let Some(role) = env::var_os("SL_PROFILE_LEASE_FIXTURE_ROLE") else {
        return;
    };
    let dir = env::var_os("SL_PROFILE_LEASE_FIXTURE_DIR").unwrap();
    let dir = Path::new(&dir);
    assert!(dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("sl-profile-lease-"));
    assert_eq!(
        inspect(&dir.join("servers.json")).unwrap(),
        ProfileStorage::Present
    );
    match role.to_str().unwrap() {
        "owner" | "directory-owner" => {
            let (_named, _directory) = if role == "owner" {
                let lease = lease_file(dir);
                lease.try_lock().unwrap();
                (Some(lease), None)
            } else {
                let directory = File::open(dir).unwrap();
                (
                    None,
                    Some(super::ProfileLease::try_acquire(&directory).unwrap()),
                )
            };
            let _detached = helper(dir, "detached").spawn().unwrap();
            mark(dir, "owner-holding");
            wait_for_mark(dir, "exit-owner");
            // No File drop or explicit unlock. The kernel must release it.
            process::exit(0);
        }
        "detached" => {
            // SAFETY: setsid takes no arguments; it is called only in this
            // disposable helper, after exec, with its standard streams closed.
            let session = unsafe { libc::setsid() };
            assert_eq!(session as u32, process::id());
            mark(dir, "detached-ready");
            wait_for_mark(dir, "lease-reacquired");
            mark(dir, "detached-still-alive");
        }
        _ => panic!("unknown profile lease fixture role"),
    }
}

#[test]
fn exclusive_profile_lease_releases_at_os_exit_while_detached_child_survives() {
    let fixture = tempfile::Builder::new()
        .prefix("sl-profile-lease-")
        .tempdir()
        .unwrap();
    let dir = fixture.path().canonicalize().unwrap();
    let vault = dir.join(".launcher-vault");
    fs::DirBuilder::new().mode(0o700).create(&vault).unwrap();
    private_file(&dir.join("servers.json"), b"legacy fixture");
    private_file(&vault.join("active.v1"), b"");
    private_file(
        &vault.join("settings.slvault"),
        b"layout fixture; not encrypted",
    );
    private_file(&dir.join(LEASE), b"");

    let profile = dir.join("servers.json");
    assert_eq!(inspect(&profile).unwrap(), ProfileStorage::Present);
    let lock = lease_file(&dir);
    let inode = lock.metadata().unwrap().ino();
    lock.try_lock().unwrap();
    drop(lock);

    let mut owner = Owner(helper(&dir, "owner").spawn().unwrap());
    wait_for_mark(&dir, "owner-holding");
    wait_for_mark(&dir, "detached-ready");
    assert!(owner.0.try_wait().unwrap().is_none());
    assert!(matches!(
        lease_file(&dir).try_lock(),
        Err(TryLockError::WouldBlock)
    ));
    assert_eq!(inspect(&profile).unwrap(), ProfileStorage::Present);
    assert!(matches!(
        lease_file(&dir).try_lock(),
        Err(TryLockError::WouldBlock)
    ));

    mark(&dir, "exit-owner");
    assert!(owner.wait().success());
    let successor = lease_file(&dir);
    assert_eq!(successor.metadata().unwrap().ino(), inode);
    successor.try_lock().unwrap();
    mark(&dir, "lease-reacquired");
    wait_for_mark(&dir, "detached-still-alive");
    assert_eq!(inspect(&profile).unwrap(), ProfileStorage::Present);
    assert_eq!(fs::read(&profile).unwrap(), b"legacy fixture");
    assert_eq!(
        fs::read(vault.join("settings.slvault")).unwrap(),
        b"layout fixture; not encrypted"
    );
    drop(successor);
}

#[test]
fn directory_lease_is_not_inherited_by_the_detached_exec_helper() {
    let fixture = tempfile::Builder::new()
        .prefix("sl-profile-lease-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let dir = fixture.path().canonicalize().unwrap();
    let vault = dir.join(".launcher-vault");
    fs::DirBuilder::new().mode(0o700).create(&vault).unwrap();
    private_file(&vault.join("active.v1"), b"");
    private_file(
        &vault.join("settings.slvault"),
        b"layout fixture; not encrypted",
    );
    let directory = File::open(&dir).unwrap();

    let mut owner = Owner(helper(&dir, "directory-owner").spawn().unwrap());
    wait_for_mark(&dir, "owner-holding");
    wait_for_mark(&dir, "detached-ready");
    assert!(owner.0.try_wait().unwrap().is_none());
    assert!(
        matches!(super::ProfileLease::try_acquire(&directory), Err(ref error)
        if error.kind() == std::io::ErrorKind::WouldBlock)
    );

    mark(&dir, "exit-owner");
    assert!(owner.wait().success());
    let successor = super::ProfileLease::try_acquire(&directory).unwrap();
    mark(&dir, "lease-reacquired");
    wait_for_mark(&dir, "detached-still-alive");
    successor.recheck(&directory).unwrap();
    assert!(!dir.join(LEASE).exists());
    assert_eq!(fs::read_dir(&vault).unwrap().count(), 2);
}
