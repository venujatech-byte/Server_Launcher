use crate::service::{spawn_piped, SpawnedIo};
use std::process::{Child, Command};

#[cfg(windows)]
pub(crate) use crate::commands::{open_system_terminal, stop_process_tree};

pub(crate) fn spawn_child(mut cmd: Command) -> std::io::Result<(Child, SpawnedIo)> {
    crate::commands::hide_console(&mut cmd);
    spawn_piped(cmd)
}

#[cfg(windows)]
pub(crate) fn interrupt(_service: &crate::service::Service, pid: u32) -> &'static str {
    // Pipes cannot deliver console control events; terminate the owned tree.
    stop_process_tree(pid);
    "[launcher] Stopped process tree"
}
