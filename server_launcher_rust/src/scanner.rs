#[path = "../../shared/scanner.rs"]
mod common;
pub use common::*;

// The Linux edition cannot verify Windows listener identity.
#[cfg(windows)]
fn process_start(_pid: u32) -> Option<u64> {
    None
}

#[cfg(windows)]
fn stop(pid: u32, start_marker: Option<u64>) -> Result<(), String> {
    if start_marker.is_none() {
        return Err("Process identity is unavailable; refresh the listener list.".into());
    }
    crate::procmgr::send_local_signal(pid, "TERM", start_marker)
}

#[cfg(windows)]
fn netstat() -> std::process::Command {
    std::process::Command::new("netstat")
}
