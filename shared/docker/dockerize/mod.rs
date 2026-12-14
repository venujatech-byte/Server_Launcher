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

/// Only retain known runtime identifiers. A saved command can contain credentials or shell syntax.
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
            .map(|template| template.command)
            .or(match command {
                "flask run" | "python -m flask run" => Some("flask"),
                "uvicorn main:app" | "uvicorn main:app --reload" => Some("fastapi"),
                "node index.js" => Some("node index.js"),
                "npm start" => Some("npm start"),
                _ => None,
            });
        Self { preset, port }
    }
}

impl Facts {
    pub(super) fn verify_remote(&self, directory: &str, current: (String, Self)) -> Result<(), String> {
        if current.0 != directory || current.1 != *self {
            return Err("SSH project metadata changed. Detect the project and review it again.".into());
        }
        Ok(())
    }
}
