/// Deletes a file or directory on the device.
pub fn delete_file(serial: &str, remote_path: &str) -> Result<(), String> {
    adb_cmd(Some(serial), &["shell", "rm", "-rf", remote_path]).map(|_| ())
}

/// Pushes a local file or directory to a remote path on the device.
pub fn push_file(serial: &str, local_path: &Path, remote_path: &str) -> Result<String, String> {
    let local_str = local_path.to_string_lossy().to_string();
    adb_cmd(Some(serial), &["push", &local_str, remote_path])
}

/// Pulls a remote file from the device to a local destination directory or file.
pub fn pull_file(serial: &str, remote_path: &str, local_dest: &Path) -> Result<String, String> {
    let local_str = local_dest.to_string_lossy().to_string();
    adb_cmd(Some(serial), &["pull", remote_path, &local_str])
}

/// Pulls a remote file or folder without overwriting an existing local item.
pub fn pull_file_to_path(serial: &str, remote_path: &str, local_path: &Path) -> Result<String, String> {
    if local_path.exists() {
        return Err(format!("{} already exists", local_path.display()));
    }
    pull_file(serial, remote_path, local_path)
}

/// Pulls a remote folder into a local directory without overwriting an existing folder.
pub fn pull_directory_to_directory(serial: &str, remote_path: &str, local_dir: &Path) -> Result<String, String> {
    let name = Path::new(remote_path).file_name().ok_or_else(|| "Invalid device path".to_string())?;
    let destination = local_dir.join(name);
    if destination.exists() {
        return Err(format!("{} already exists", destination.display()));
    }
    pull_file(serial, remote_path, &destination)
}

/// Reboots device to a specific target: "recovery", "bootloader", "fastboot", "edl", or normal system.
pub fn reboot_device(serial: &str, target: &str) -> Result<String, String> {
    let target = target.trim();
    if target.is_empty() || target == "system" {
        adb_cmd(Some(serial), &["reboot"])
    } else {
        adb_cmd(Some(serial), &["reboot", target])
    }
}

/// Sideloads an OTA update package zip in recovery mode (`adb sideload <file.zip>`).
pub fn sideload_ota(serial: &str, zip_path: &Path) -> Result<String, String> {
    let zip_str = zip_path.to_string_lossy().to_string();
    adb_cmd(Some(serial), &["sideload", &zip_str])
}

/// Generates a full Android bugreport archive to the host filesystem.
pub fn generate_bugreport(serial: &str, dest_zip: &Path) -> Result<String, String> {
    let dest_str = dest_zip.to_string_lossy().to_string();
    adb_cmd(Some(serial), &["bugreport", &dest_str])
}
