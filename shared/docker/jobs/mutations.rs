//! Track resource changes and the latest action displayed for an engine.

use super::{Job, JobSnapshot, JobState, JobTarget};
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::docker) struct Mutations(HashMap<JobTarget, Actions>);

#[derive(Default)]
struct Actions {
    pending: Vec<Job>,
    latest: Option<JobSnapshot>,
}

#[derive(Default)]
pub(in crate::docker) struct Update<'a> {
    pub(in crate::docker) busy: bool,
    pub(in crate::docker) changed: bool,
    pub(in crate::docker) latest: Option<&'a JobSnapshot>,
}

impl Mutations {
    pub(in crate::docker) fn push(&mut self, job: Job) {
        let snapshot = job.snapshot();
        let actions = self.0.entry(snapshot.target.clone()).or_default();
        actions.latest = Some(snapshot);
        actions.pending.push(job);
    }

    pub(in crate::docker) fn poll(&mut self, target: &JobTarget) -> Update<'_> {
        let Some(actions) = self.0.get_mut(target) else {
            return Update::default();
        };
        let mut changed = false;
        actions.pending.retain(|job| {
            let data = job.data.lock().unwrap();
            // An earlier job can finish after a later queued job is canceled.
            if let Some(latest) = &mut actions.latest {
                if latest.id == data.id && latest.state != data.state {
                    *latest = data.clone();
                }
            }
            let active = matches!(data.state, JobState::Queued | JobState::Running);
            changed |= !active;
            active
        });
        Update {
            busy: !actions.pending.is_empty(),
            changed,
            latest: actions.latest.as_ref(),
        }
    }
}
