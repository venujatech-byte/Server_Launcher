//! Verify SSH file integrity, conflict detection and safe replacement.

use super::*;
#[cfg(unix)]
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[cfg(unix)]
#[test]
fn ssh_save_script_rechecks_stamps_and_never_overwrites_a_new_file() {
    let root = tempfile::Builder::new()
        .prefix("SSH project's ")
        .tempdir()
        .unwrap();
    let path = root.path().join("Dockerfile");
    let directory = root.path().canonicalize().unwrap();
    let directory = directory.to_str().unwrap();
    let output = Command::new("sh")
        .args(["-c", &prepare_script(directory, false, false)])
        .output()
        .unwrap();
    assert!(output.status.success());
    let inspection = String::from_utf8(output.stdout).unwrap();
    let mut lines = inspection.lines();
    let host = serde_json::from_value(serde_json::json!({
        "id": "test", "name": "SSH fixture", "host": "example.invalid"
    }))
    .unwrap();
    let review = RemoteWriteReview {
        host: Arc::new(host),
        directory: directory.into(),
        directory_id: lines.next().unwrap().into(),
        asset: Asset::Dockerfile,
        original: None,
        proposed: "FROM scratch\n".into(),
    };
    let save = |payload: &[u8]| {
        let mut child = Command::new("sh")
            .args(["-c", &review.write_script(false)])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload)
            .unwrap();
        child.wait().unwrap()
    };
    assert!(!save(b"FROM").success());
    assert!(!path.exists());
    assert!(save(review.proposed.as_bytes()).success());
    assert_eq!(fs::read_to_string(&path).unwrap(), review.proposed);
    fs::write(&path, "FROM alpine\n").unwrap();
    assert_eq!(save(review.proposed.as_bytes()).code(), Some(3));
    assert_eq!(fs::read_to_string(&path).unwrap(), "FROM alpine\n");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}


#[test]
fn ssh_review_checks_the_original_file_content_before_diffing() {
    let digest = format!("{:x}", Sha256::digest(b"abc"));
    assert_eq!(Existing::decode("stamp", &digest, "YWJj").unwrap().unwrap().text, "abc");
    assert!(Existing::decode("stamp", &digest, "YWJk").is_err());
    assert!(Existing::decode("-", &digest, "YWJj").is_err());
    assert!(Existing::decode("-", "-", "").unwrap().is_none());
}

#[test]
fn review_requires_each_requested_file_in_script_order() {
    let mut lines = "Dockerfile\t-\t-\t\nDockerfile\t-\t-\t\n".lines();
    assert!(read_record(&mut lines, Asset::Dockerfile).unwrap().is_none());
    assert!(read_record(&mut lines, Asset::Ignore).is_err());
    assert!(read_record(&mut lines, Asset::Compose).is_err());
}
