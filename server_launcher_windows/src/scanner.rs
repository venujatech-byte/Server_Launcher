#[path = "../../shared/scanner.rs"]
mod common;
pub use common::*;

#[cfg(windows)]
use crate::procmgr::{force_stop_windows_process as stop, windows_process_start_marker as process_start};

#[cfg(windows)]
fn netstat() -> std::process::Command {
    let mut cmd = std::process::Command::new("netstat.exe");
    crate::commands::hide_console(&mut cmd);
    cmd
}
