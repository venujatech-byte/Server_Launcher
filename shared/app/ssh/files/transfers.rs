use super::{
    backend::{self, Event},
    model, SshRemoteHost,
};
use crate::remote::{build_scp_command, shell_quote, ssh_file_transfer_output, TransferCapture};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(crate) struct Progress {
    pub direction: &'static str,
    pub name: String,
    pub next: Option<String>,
    pub completed: usize,
    pub count: usize,
    pub bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed: Option<u64>,
}

#[derive(Debug)]
pub(super) enum Transfer {
    UploadFiles(String),
    UploadFolder(String),
    Dropped(String, Vec<PathBuf>),
    Download(Vec<String>, bool),
    ClipboardDownload(Vec<String>, PathBuf),
}

pub(super) fn run(
    host: &SshRemoteHost,
    request: Transfer,
    tx: &Sender<Event>,
    ctx: &egui::Context,
    cancel: &AtomicBool,
    proof: &TransferCapture,
) -> Result<String, String> {
    let picker = || crate::file_picker::FileDialog::new().set_title("Choose files or a folder");
    match request {
        Transfer::UploadFiles(directory) => upload(
            host,
            &directory,
            picker().pick_files().unwrap_or_default(),
            tx,
            ctx,
            cancel,
            proof,
        ),
        Transfer::UploadFolder(directory) => upload(
            host,
            &directory,
            picker().pick_folder().into_iter().collect(),
            tx,
            ctx,
            cancel,
            proof,
        ),
        Transfer::Dropped(directory, paths) => upload(host, &directory, paths, tx, ctx, cancel, proof),
        Transfer::Download(paths, single_file) => {
            let chosen = if single_file {
                let Some(path) = picker()
                    .set_title("Save remote file")
                    .set_file_name(paths[0].rsplit('/').next().unwrap_or("Download"))
                    .save_file()
                else {
                    return Ok("Download cancelled.".into());
                };
                let directory = path
                    .parent()
                    .ok_or("Invalid download destination.")?
                    .to_owned();
                (directory, vec![path])
            } else {
                let Some(directory) = picker()
                    .set_title("Choose the download destination")
                    .pick_folder()
                else {
                    return Ok("Download cancelled.".into());
                };
                let destinations: Result<Vec<_>, _> = paths
                    .iter()
                    .map(|source| {
                        let name = source
                            .rsplit('/')
                            .next()
                            .filter(|name| model::valid_name(name))
                            .ok_or("Invalid remote file name.")?;
                        Ok::<_, &str>(directory.join(name))
                    })
                    .collect();
                (directory, destinations?)
            };
            let (directory, destinations) = chosen;
            download(host, &paths, &directory, destinations, tx, ctx, cancel, proof)
        }
        Transfer::ClipboardDownload(paths, directory) => {
            if paths.is_empty() {
                return Err("The remote clipboard did not contain downloadable files.".into());
            }
            let mut names = std::collections::BTreeSet::new();
            let destinations = paths.iter().map(|source| {
                let name = source.rsplit('/').next()
                    .filter(|name| model::valid_name(name))
                    .ok_or("Invalid remote file name.")?;
                #[cfg(windows)]
                let destination_name = name.to_lowercase();
                #[cfg(not(windows))]
                let destination_name = name;
                if !names.insert(destination_name) {
                    return Err("Remote clipboard files contain duplicate names.");
                }
                Ok::<_, &str>(directory.join(name))
            }).collect::<Result<Vec<_>, _>>()?;
            download(host, &paths, &directory, destinations, tx, ctx, cancel, proof)
        }
    }
}

fn download(
    host: &SshRemoteHost,
    paths: &[String],
    directory: &Path,
    destinations: Vec<PathBuf>,
    tx: &Sender<Event>,
    ctx: &egui::Context,
    cancel: &AtomicBool,
    proof: &TransferCapture,
) -> Result<String, String> {
    for destination in &destinations {
        if destination.parent() != Some(directory) {
            return Err("A remote item name is incompatible with the local filesystem.".into());
        }
        check_local_destination(destination)?;
    }
    for (index, (source, destination)) in paths.iter().zip(destinations).enumerate() {
        let name = source.rsplit('/').next().unwrap_or(source);
        check_local_destination(&destination)?;
        // OpenSSH's SFTP transport glob-matches remote download paths.
        let mut literal = String::new();
        for ch in source.chars() {
            if matches!(ch, '\\' | '*' | '?' | '[' | ']') {
                literal.push('\\');
            }
            literal.push(ch);
        }
        let staging = tempfile::Builder::new()
            .prefix(".server-launcher-")
            .tempdir_in(directory)
            .map_err(|error| format!("Could not stage download: {error}"))?;
        let staged = staging.path().join("item");
        let mut command = build_scp_command(host);
        command.current_dir(staging.path())
            .arg("-r")
            .arg("--")
            .arg(remote_operand(host, &literal))
            .arg("./item");
        let progress = Progress {
            direction: "Downloading",
            name: name.escape_debug().to_string(),
            next: paths.get(index + 1).and_then(|path| path.rsplit('/').next())
                .map(|name| name.escape_debug().to_string()),
            completed: index,
            count: paths.len(),
            bytes: 0,
            total_bytes: remote_bytes(host, source, cancel, proof),
            speed: None,
        };
        transfer_with_progress(host, command, cancel, tx, ctx, progress, proof, |_| local_bytes(&staged))?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Download cancelled.".into());
        }
        publish_download(&staged, &destination)
            .map_err(|error| format!("Could not save {}: {error}", name.escape_debug()))?;
    }
    Ok(format!("Downloaded {} item(s).", paths.len()))
}

#[cfg(target_os = "linux")]
fn publish_download(staged: &Path, destination: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let staged = CString::new(staged.as_os_str().as_bytes())?;
    let destination = CString::new(destination.as_os_str().as_bytes())?;
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            staged.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(windows)]
fn publish_download(staged: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileW(existing: *const u16, new: *const u16) -> i32;
    }
    let wide_path = |path: &Path| {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect::<Vec<_>>()
    };
    let staged = wide_path(staged);
    let destination = wide_path(destination);
    if unsafe { MoveFileW(staged.as_ptr(), destination.as_ptr()) } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn publish_download(staged: &Path, destination: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let staged = CString::new(staged.as_os_str().as_bytes())?;
    let destination = CString::new(destination.as_os_str().as_bytes())?;
    let result = unsafe { libc::renamex_np(staged.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn publish_download(_staged: &Path, _destination: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "Safe file publication is unavailable on this platform"))
}

fn check_local_destination(path: &Path) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Invalid download destination.")?;
    if cfg!(windows) {
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
            || (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.chars().count() == 4
                && stem.ends_with(['1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³']);
        if reserved
            || name.ends_with([' ', '.'])
            || name.contains([':', '\\', '<', '>', '"', '|', '?', '*'])
            || name.chars().any(char::is_control)
        {
            return Err(format!(
                "Unsupported Windows file name: {}",
                name.escape_debug()
            ));
        }
    }
    match std::fs::symlink_metadata(path) {
        Ok(_) => Err(format!(
            "Destination already exists: {}",
            name.escape_debug()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn upload(
    host: &SshRemoteHost,
    directory: &str,
    paths: Vec<PathBuf>,
    tx: &Sender<Event>,
    ctx: &egui::Context,
    cancel: &AtomicBool,
    proof: &TransferCapture,
) -> Result<String, String> {
    if paths.is_empty() {
        return Ok("Upload cancelled.".into());
    }
    let current_dir = std::env::current_dir()
        .map_err(|error| format!("Could not resolve the local upload folder: {error}"))?;
    let paths = paths.into_iter().map(|path| absolute_upload_path(path, &current_dir)).collect::<Vec<_>>();
    let mut names = std::collections::BTreeSet::new();
    for path in &paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| model::valid_name(name))
            .ok_or("Unsupported local file name.")?;
        let metadata = std::fs::metadata(path).map_err(|error| {
            format!("Could not access copied file {}: {error}", name.escape_debug())
        })?;
        if !metadata.is_file() && !metadata.is_dir() {
            return Err(format!("Copied item {} is not a file or folder.", name.escape_debug()));
        }
        if !names.insert(name) {
            return Err(format!("Duplicate upload name: {name}"));
        }
        let target = shell_quote(&model::join(directory, name));
        backend::execute_transfer(host, &format!("if [ -e {target} ] || [ -L {target} ]; then printf 'Destination already exists: %s\\n' {target} >&2; exit 1; fi"), 15, Some(cancel), proof)?;
    }
    for (index, path) in paths.iter().enumerate() {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Invalid upload name.")?;

        let staging = remote_staging_directory(host, directory, cancel, proof)?;
        let parent = staging.rsplit_once('/')
            .map(|(parent, _)| parent)
            .filter(|parent| !parent.is_empty())
            .unwrap_or("/");
        let staging_arg = shell_quote(&staging);
        let scope = format!(
            "CDPATH= cd -P -- {} && [ \"$(pwd -P)\" = {} ] && [ -d {staging_arg} ] && [ ! -L {staging_arg} ]",
            shell_quote(directory),
            shell_quote(parent),
        );
        let staged = model::join(&staging, name);
        let mut command = build_scp_command(host);
        command
            .arg("-r")
            .arg("--")
            .arg(path)
            .arg(remote_operand(host, &staging));
        let progress = Progress {
            direction: "Uploading",
            name: name.escape_debug().to_string(),
            next: paths
                .get(index + 1)
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().escape_debug().to_string()),
            completed: index,
            count: paths.len(),
            bytes: 0,
            total_bytes: local_bytes(path),
            speed: None,
        };
        let result = transfer_with_progress(host, command, cancel, tx, ctx, progress, proof, |stop| {
            remote_bytes(host, &staged, stop, proof)
        }).and_then(|()| {
            if cancel.load(Ordering::Relaxed) {
                return Err("Upload cancelled.".into());
            }
            let publish = backend::move_without_overwrite(&staged, name);
            let staging = shell_quote(&staging);
            let command = format!("{scope} && [ -d {staging} ] && [ ! -L {staging} ] && {publish}");
            backend::execute_transfer(host, &command, 15, None, proof).map(|_| ())
        });
        let remove = if result.is_ok() { "rmdir --" } else { "rm -rf --" };
        let cleanup = backend::execute_transfer(
            host,
            &format!("{scope} && {remove} {staging_arg}"),
            15,
            None,
            proof,
        );
        match (result, cleanup) {
            (Ok(()), Ok(_)) => {}
            (Err(error), Ok(_)) => return Err(error),
            (Ok(()), Err(error)) => {
                return Err(format!("Uploaded {}, but temporary upload cleanup failed: {error}", name.escape_debug()));
            }
            (Err(error), Err(cleanup_error)) => {
                return Err(format!("{error} Temporary upload cleanup failed: {cleanup_error}"));
            }
        }
    }
    Ok(format!("Uploaded {} item(s).", paths.len()))
}

fn remote_staging_directory(
    host: &SshRemoteHost,
    directory: &str,
    cancel: &AtomicBool,
    proof: &TransferCapture,
) -> Result<String, String> {
    let directory = shell_quote(directory);
    let output = backend::execute_transfer(
        host,
        &format!(r#"CDPATH= cd -P -- {directory} && mktemp -d -- "$(pwd -P)/.server-launcher-XXXXXXXX""#),
        15,
        Some(cancel),
        proof,
    )?;
    let path = std::str::from_utf8(&output)
        .map_err(|_| "Could not read the temporary upload path.")?
        .strip_suffix('\n')
        .ok_or("Could not read the temporary upload path.")?;
    let suffix = path.rsplit('/').next()
        .and_then(|name| name.strip_prefix(".server-launcher-"));
    if !path.starts_with('/') || !suffix.is_some_and(|name| {
        name.len() == 8 && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
    }) {
        return Err("The remote host returned an invalid temporary upload path.".into());
    }
    Ok(path.to_owned())
}

fn absolute_upload_path(path: PathBuf, current_dir: &Path) -> PathBuf {
    if path.is_absolute() { path } else { current_dir.join(path) }
}

fn remote_operand(host: &SshRemoteHost, path: &str) -> String {
    let hostname = host
        .host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if hostname.contains(':') {
        format!("{}@[{hostname}]:{path}", host.user.trim())
    } else {
        format!("{}@{hostname}:{path}", host.user.trim())
    }
}

fn local_bytes(path: &Path) -> Option<u64> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if metadata.is_file() {
        return Some(metadata.len());
    }
    if !metadata.is_dir() {
        return Some(0);
    }
    let mut pending = vec![path.to_owned()];
    let mut bytes = 0u64;
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).ok()?.flatten() {
            let Ok(metadata) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                bytes = bytes.saturating_add(metadata.len());
            }
        }
    }
    Some(bytes)
}

fn remote_bytes(host: &SshRemoteHost, path: &str, stop: &AtomicBool, proof: &TransferCapture) -> Option<u64> {
    let path = shell_quote(path);
    let command = format!(
        r#"if [ -f {path} ]; then stat -c %s -- {path}; elif [ -d {path} ]; then find {path} -type f -printf '%s\n' | awk '{{sum += $1}} END {{printf "%.0f", sum}}'; fi"#
    );
    let output = ssh_file_transfer_output(
        Some(host),
        crate::remote::build_ssh_command(host, &command),
        Duration::from_secs(5),
        Some(stop),
        proof,
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn transfer_with_progress(
    host: &SshRemoteHost,
    command: std::process::Command,
    cancel: &AtomicBool,
    tx: &Sender<Event>,
    ctx: &egui::Context,
    mut progress: Progress,
    proof: &TransferCapture,
    measure: impl Fn(&AtomicBool) -> Option<u64> + Send,
) -> Result<(), String> {
    let report = |progress: &Progress| {
        let _ = tx.send(Event::Progress(progress.clone()));
        ctx.request_repaint();
    };
    report(&progress);
    let stop = AtomicBool::new(false);
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let stop = &stop;
        scope.spawn(move || {
            let mut last_sample = Instant::now();
            while matches!(
                wait.recv_timeout(Duration::from_secs(1)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                if cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(bytes) = measure(stop) {
                    let elapsed = last_sample.elapsed().as_secs_f64().max(0.001);
                    progress.speed =
                        Some((bytes.saturating_sub(progress.bytes) as f64 / elapsed) as u64);
                    progress.bytes = bytes;
                    last_sample = Instant::now();
                    report(&progress);
                }
            }
        });
        let result = transfer(host, command, cancel, proof);
        stop.store(true, Ordering::Relaxed);
        let _ = done.send(());
        result
    })
}

fn transfer(host: &SshRemoteHost, command: std::process::Command, cancel: &AtomicBool, proof: &TransferCapture) -> Result<(), String> {
    let output = ssh_file_transfer_output(Some(host), command, Duration::from_secs(3600), Some(cancel), proof)
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(if error.trim().is_empty() {
        format!("SCP exited with {}", output.status)
    } else {
        error.into_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::absolute_upload_path;
    use std::path::{Path, PathBuf};

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn staged_downloads_keep_existing_targets_and_publish_complete_directories() {
        let root = tempfile::tempdir().unwrap();
        let staged = root.path().join("partial");
        std::fs::create_dir(&staged).unwrap();
        std::fs::write(staged.join("item"), b"complete").unwrap();
        let destination = root.path().join("final");
        std::fs::create_dir(&destination).unwrap();
        assert!(super::publish_download(&staged, &destination).is_err());
        assert!(!destination.join("item").exists());
        assert!(staged.join("item").is_file());
        std::fs::remove_dir(&destination).unwrap();
        super::publish_download(&staged, &destination).unwrap();
        assert_eq!(std::fs::read(destination.join("item")).unwrap(), b"complete");
        assert!(!staged.exists());
    }

    #[test]
    fn upload_paths_are_made_absolute_before_scp() {
        let working_directory = Path::new("/tmp/clipboard-upload");
        let relative = absolute_upload_path(PathBuf::from("./server_launcher"), working_directory);
        assert!(relative.is_absolute());
        assert_eq!(
            relative,
            working_directory.join("./server_launcher")
        );
        let absolute_path = PathBuf::from("/home/user/server_launcher");
        assert_eq!(absolute_upload_path(absolute_path.clone(), working_directory), absolute_path);
    }
}


#[cfg(all(test, target_os = "linux"))]
#[path = "transfer_retirement_fixture.rs"]
mod retirement_fixture;
