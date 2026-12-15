pub mod credential_store;
pub mod launcher_logs;
pub mod vault;
pub mod runtime_work;

/// Background console programs must not flash a console over the GUI.
pub fn hide_console(command: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Protect the Linux process before reading credentials or launching a viewer.
#[cfg(target_os = "linux")]
pub fn disable_process_dumps() -> std::io::Result<()> {
    // SAFETY: PR_SET_DUMPABLE takes a scalar flag and does not dereference pointers.
    let result = unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0 as libc::c_ulong) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
