//! Regression tests for project prefill and console ownership.

use super::*;

#[test]
fn review_prefills_the_owner_machine_and_saved_folder() {
    let logs = Arc::new(Mutex::new(VecDeque::new()));
    let local = ProjectReview::new("local".into(), ".".into(), Arc::downgrade(&logs));
    assert!(Path::new(&local.directory).is_absolute());
    assert_eq!(local.target, local.source);

    let remote = SshProject::new("~/workspace/my app".into());
    let mut review = ProjectReview::new(
        "saved-ssh".into(),
        remote.directory.clone(),
        Arc::downgrade(&remote.logs),
    );
    assert_eq!(review.directory, "~/workspace/my app");
    assert_eq!(review.source, "saved-ssh");
    assert_eq!(review.target, "saved-ssh");
    assert!(review.detecting.is_none());
    assert!(review.last_build.is_none());
    assert!(!Arc::ptr_eq(&review.console.upgrade().unwrap(), &logs));

    drop(remote);
    assert!(!review.render(&Context::default(), &[], &mut DockerPage::default()));
}
