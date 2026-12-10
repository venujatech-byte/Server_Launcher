//! Read project metadata without executing project code.

pub(super) mod files;
pub(super) mod remote_files;
pub(super) mod templates;
pub mod review;

mod backend;
#[cfg(test)]
mod tests;

pub(super) use backend::{detect, detect_local, detect_remote, Facts, LockStatus, PackageManager};
