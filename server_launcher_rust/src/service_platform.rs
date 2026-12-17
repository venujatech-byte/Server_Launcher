// The Linux edition keeps its legacy fallbacks when compiled for a non-Unix target.
pub(crate) use crate::service::spawn_piped as spawn_child;

#[cfg(windows)]
pub(crate) fn stop_process_tree(pid: u32) {
    // Kill process tree cleanly on Windows
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .output();
}

#[cfg(windows)]
pub(crate) fn interrupt(service: &crate::service::Service, _pid: u32) -> &'static str {
    // On Windows fallback to sending empty line or stopping
    service.send_input("\x03");
    "[launcher] Sent interrupt (SIGINT)"
}

#[cfg(windows)]
pub(crate) fn open_system_terminal(cwd: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("cmd.exe")
        .arg("/D")
        .current_dir(cwd)
        .creation_flags(0x00000010)
        .spawn()
        .map_err(|e| format!("Failed to spawn cmd: {}", e))?;
    Ok(())
}
