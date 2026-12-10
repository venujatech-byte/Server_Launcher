//! Track the disk usage and maintenance dialog for the selected engine.

mod backend;
mod dialog_prune;
#[cfg(test)]
mod tests;

use super::{containers::spawn, jobs::{Job, JobTarget}, Engine};
use backend::{report, Report};
use egui::Ui;
use std::sync::mpsc::Receiver;

pub struct Maintenance {
    open: bool,
    target: Option<JobTarget>,
    pending: Option<Receiver<Result<Report, String>>>,
    report: Option<Result<Report, String>>,
    days: u16,
    confirm: Option<u16>,
    error: Option<String>,
    jobs: Vec<Job>,
}

impl Default for Maintenance {
    fn default() -> Self {
        Self {
            open: false,
            target: None,
            pending: None,
            report: None,
            days: 7,
            confirm: None,
            error: None,
            jobs: Vec::new(),
        }
    }
}

impl Maintenance {
    pub fn close(&mut self) {
        self.open = false;
        self.confirm = None;
        self.error = None;
    }

    pub fn open(&mut self, ui: &Ui, engine: &Engine) {
        self.open = true;
        self.confirm = None;
        self.target = Some(engine.job_target());
        self.request(ui, engine);
    }

    fn request(&mut self, ui: &Ui, engine: &Engine) {
        self.report = None;
        self.pending = Some(spawn(ui, engine, report));
    }
}
