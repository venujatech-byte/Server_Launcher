//! Review and queue Compose operations against a specific project.

mod backend;
mod dialog_confirm;
mod dialog_down;
mod dialog_up;
mod preflight;
#[cfg(test)]
mod tests;
mod view;
use preflight::{footprint, verify_managed_assets, Footprint};
pub(in crate::docker) use preflight::{logs_command, verified_container_ids};

use crate::docker::{
    compose::{capture, compose_command, Project},
    ui_kit::requests::Read,
    jobs::{Job, JobQueue, JobState, JobTarget},
    parse_json_lines, Engine,
};
use serde::Deserialize;
use std::{collections::HashMap, process::Command};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Build,
    Pull,
    Up,
    Stop,
    Restart,
    Down,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Build => "Build",
            Self::Pull => "Pull",
            Self::Up => "Up",
            Self::Stop => "Stop",
            Self::Restart => "Restart",
            Self::Down => "Down",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Pull => "pull",
            Self::Up => "up",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Down => "down",
        }
    }

    fn needs_containers(self) -> bool {
        matches!(self, Self::Stop | Self::Restart | Self::Down)
    }
}

#[derive(Default)]
struct Options {
    volumes: bool,
    orphans: bool,
    reuse: bool,
}

struct Confirm {
    action: Action,
    project: Project,
    effective_digest: [u8; 32],
    check: Option<Read<Footprint>>,
    result: Option<Result<Footprint, String>>,
    options: Options,
    error: Option<String>,
}

struct Record {
    job: Job,
    pending: bool,
}

#[derive(Default)]
pub(in crate::docker) struct Actions {
    confirm: Option<Confirm>,
    records: HashMap<JobTarget, HashMap<Project, Record>>,
}

impl Actions {
    pub fn close(&mut self) {
        self.confirm = None;
    }

    pub fn tick(&mut self, target: &JobTarget) -> bool {
        let Some(projects) = self.records.get_mut(target) else { return false };
        let mut changed = false;
        for record in projects.values_mut().filter(|record| record.pending) {
            if !matches!(record.job.snapshot().state, JobState::Queued | JobState::Running) {
                record.pending = false;
                changed = true;
            }
        }
        changed
    }
}
