//! Track the disk usage and maintenance dialog for the selected engine.

mod backend;
mod dialog_prune;
#[cfg(test)]
mod tests;
mod usage;

use super::{
    jobs::{JobTarget, Mutations},
    ui_kit::requests::Read,
    Engine,
};
use backend::{report, Report};
use egui::Ui;
use std::time::Instant;

pub struct Maintenance {
    open: bool,
    target: Option<JobTarget>,
    pending: Option<Read<Report>>,
    report: Option<Result<Report, String>>,
    updated_at: Option<Instant>,
    days: u16,
    confirm: Option<u16>,
    error: Option<String>,
    jobs: Mutations,
}

impl Default for Maintenance {
    fn default() -> Self {
        Self {
            open: false,
            target: None,
            pending: None,
            report: None,
            updated_at: None,
            days: 7,
            confirm: None,
            error: None,
            jobs: Mutations::default(),
        }
    }
}

impl Maintenance {
    pub fn close(&mut self) {
        self.open = false;
        self.pending = None;
        self.confirm = None;
        self.error = None;
    }

    pub fn open(&mut self, ui: &Ui, engine: &Engine) {
        self.open = true;
        self.confirm = None;
        self.target = Some(engine.job_target());
        self.report = None;
        self.updated_at = None;
        self.request(ui, engine);
    }

    fn request(&mut self, ui: &Ui, engine: &Engine) {
        self.pending = Some(Read::start(ui, engine, report));
    }
}
