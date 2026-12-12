//! Track resource changes and the latest action displayed for an engine.

use super::{Job, JobSnapshot, JobState, JobTarget};

#[derive(Default)]
pub(in crate::docker) struct Mutations(Vec<(Job, JobState)>);

#[derive(Default)]
pub(in crate::docker) struct Update {
    pub(in crate::docker) busy: bool,
    pub(in crate::docker) changed: bool,
    pub(in crate::docker) latest: Option<JobSnapshot>,
}

impl Mutations {
    pub(in crate::docker) fn push(&mut self, job: Job) {
        self.0.push((job, JobState::Queued));
    }

    pub(in crate::docker) fn poll(&mut self, target: &JobTarget) -> Update {
        let mut update = Update::default();
        for (job, prior) in &mut self.0 {
            let snapshot = job.snapshot();
            if &snapshot.target != target {
                continue;
            }
            if matches!(snapshot.state, JobState::Queued | JobState::Running) {
                update.busy = true;
            } else if snapshot.state != *prior {
                update.changed = true;
            }
            *prior = snapshot.state;
            update.latest = Some(snapshot);
        }
        update
    }
}
