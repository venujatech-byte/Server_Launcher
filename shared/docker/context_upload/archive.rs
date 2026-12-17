//! Pack the reviewed snapshot and verify its checksum before extracting it over SSH.

use super::*;

pub(super) fn pack(root: &Path, archive: &tempfile::NamedTempFile, cancel: &AtomicBool) -> Result<(), String> {
    let output = archive.as_file().try_clone().map_err(describe)?;
    let mut command = Command::new("tar");
    command
        .current_dir(root)
        .env_remove("TAR_OPTIONS")
        .args(["-cf", "-", "--", "."])
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start local tar: {error}"))?;
    let start = Instant::now();
    loop {
        if cancel.load(Ordering::Acquire) || start.elapsed() >= Duration::from_secs(60) {
            super::super::stop_stream(&mut child);
            return Err("Preparing the upload was canceled or timed out.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("Local tar could not package the reviewed context.".into()),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(error) => {
                super::super::stop_stream(&mut child);
                return Err(describe(error));
            }
        }
    }
}

pub(in crate::docker) fn digest(mut file: impl Read, cancel: &AtomicBool) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&buffer[..count]);
    }
}

pub fn remote_prefix(digest: &str) -> String {
    format!(
        r#"unset TAR_OPTIONS
umask 077
stage=$(mktemp -d "${{TMPDIR:-/tmp}}/server-launcher-context.XXXXXXXX") || exit 1
trap 'rm -rf -- "$stage"' 0
trap 'exit 125' HUP INT TERM
cat > "$stage/context.tar" || exit 1
actual=$(sha256sum -- "$stage/context.tar") || exit 1
if [ "${{actual%% *}}" != {} ]; then
    printf '%s\n' 'Build context checksum did not match.' >&2
    exit 1
fi
mkdir -- "$stage/context" || exit 1
tar --no-same-owner -xf "$stage/context.tar" -C "$stage/context" || exit 1
cd -- "$stage/context" || exit 1
"#,
        super::super::quote_posix(digest)
    )
}
