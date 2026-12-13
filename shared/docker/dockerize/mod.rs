//! Read project metadata without executing project code.

pub(super) mod files;
pub(super) mod remote_files;
pub(super) mod templates;
pub mod review;

mod backend;
mod services;
#[cfg(test)]
mod tests;

pub(super) use backend::{detect, detect_local, detect_remote, Facts, LockStatus, PackageManager};

/// Only retain catalog identifiers. A saved command can contain credentials or shell syntax.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Launch {
    preset: Option<&'static str>,
    port: u16,
}

impl Launch {
    fn new(command: &str, port: u16) -> Self {
        let command = command.trim();
        let preset = crate::modals::SERVER_TEMPLATES.iter()
            .find(|template| template.command == command)
            .map(|template| template.command);
        Self { preset, port }
    }
}
