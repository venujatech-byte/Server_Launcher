//! Verify lifecycle notifications and scoped completion handling.

use super::*;
use crate::docker::{
    jobs::{JobEngine, JobOutput},
    EngineTarget,
};
use std::{sync::mpsc, time::Duration};

#[test]
fn lifecycle_completion_is_consumed_once_by_its_engine() {
    let target = EngineTarget::new("fixture").unwrap();
    let mut queue = JobQueue::default();
    let (notify, wakes) = mpsc::channel();
    queue.wake_on_change(move || {
        let _ = notify.send(());
    });
    let job = queue
        .submit_checked(
            JobEngine::Local(&target),
            "container",
            &["stop", "--", &"a".repeat(64)],
            Duration::from_secs(1),
            JobOutput::Hidden,
            Some(Box::new(|_| {
                Err("Fixture stops before running Docker.".into())
            })),
        )
        .unwrap();
    while job.snapshot().state != JobState::Failed {
        wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    }

    let target = Engine::Local(target);
    let other = Engine::Local(EngineTarget::new("other").unwrap());
    let mut lifecycle = Lifecycle {
        jobs: vec![Record {
            job,
            previous: JobState::Queued,
            notification: Some("Stop fixture".into()),
        }],
        ..Default::default()
    };
    assert!(!lifecycle.take_completed(&other));
    assert!(lifecycle.take_completed(&target));
    assert!(!lifecycle.take_completed(&target));
    assert_eq!(
        lifecycle.take_notification(),
        Some(("Stop fixture failed. See Jobs for details.".into(), true))
    );
    assert!(lifecycle.take_notification().is_none());
}

impl Lifecycle {
    pub(in crate::docker) fn review_fixture_removal(&mut self) {
        let details = serde_json::json!({
            "Id": "a".repeat(64), "Name": "/fixture", "State": {"Status": "exited"}
        });
        self.review_action(&details, Action::Remove).unwrap();
    }

    pub(in crate::docker) fn has_review(&self) -> bool {
        self.review.is_some()
    }
}
