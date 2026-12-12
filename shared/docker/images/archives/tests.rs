//! Verify image archive transfer integrity and safe file handling.

use super::*;

#[test]
fn existing_archive_is_not_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("image.tar");
    std::fs::write(&path, b"existing").unwrap();
    let incoming = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
    assert_eq!(
        persist(incoming, &path).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(std::fs::read(path).unwrap(), b"existing");
}

#[cfg(unix)]
#[test]
fn archive_import_rejects_a_fifo_without_waiting_for_a_writer() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("archive.tar");
    assert!(std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap()
        .success());
    assert_eq!(
        open_archive(&path).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}

#[test]
fn remote_load_checks_the_staged_bytes_before_dispatch() {
    let target = crate::docker::EngineTarget::endpoint("unix:///var/run/docker.sock").unwrap();
    let script =
        verified_load_script(&DockerCommand::new(&target, "image").arg("load"), "digest");
    assert!(script.find("sha256sum").unwrap() < script.find("'load'").unwrap());
    assert!(script.contains("trap 'rm -f --"));
}
