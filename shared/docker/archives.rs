use super::{
    image_actions::valid_reference,
    jobs::{Job, JobEngine, JobQueue},
    DockerCommand, Engine,
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub enum Archive {
    Import {
        engine: Engine,
        path: PathBuf,
    },
    Export {
        engine: Engine,
        path: PathBuf,
        id: String,
        reference: String,
    },
}

impl Archive {
    pub(super) fn operation(&self) -> &'static str {
        match self {
            Self::Import { .. } => "import",
            Self::Export { .. } => "export",
        }
    }

    pub(super) fn job_details(&self) -> super::jobs::JobDetails {
        let (label, path) = match self {
            Self::Import { path, .. } => ("Import image archive", path),
            Self::Export { path, .. } => ("Export image archive", path),
        };
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(180)
            .collect::<String>();
        super::jobs::JobDetails::new(
            if name.is_empty() {
                label.into()
            } else {
                format!("{label} · {name}")
            },
            super::jobs::Probe::Engine,
        )
    }

    pub fn enqueue(self, queue: &mut JobQueue) -> Result<Job, String> {
        let engine = match &self {
            Self::Import { engine, .. } | Self::Export { engine, .. } => engine.clone(),
        };
        queue
            .submit_archive(
                match &engine {
                    Engine::Local(target) => JobEngine::Local(target),
                    Engine::Remote(engine) => JobEngine::Ssh(engine),
                },
                self,
            )
            .map_err(|error| error.to_string())
    }

    pub fn run(self, cancel: &AtomicBool, timeout: Duration) -> io::Result<Output> {
        match self {
            Self::Import { engine, path } => import(&engine, &path, cancel, timeout),
            Self::Export {
                engine,
                path,
                id,
                reference,
            } => export(&engine, &path, &id, &reference, cancel, timeout),
        }
    }
}

fn import(
    engine: &Engine,
    path: &Path,
    cancel: &AtomicBool,
    timeout: Duration,
) -> io::Result<Output> {
    let mut file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Choose a regular image archive file."));
    }
    let docker = DockerCommand::new(engine.target(), "image").arg("load");
    let command = match engine {
        Engine::Local(_) => engine.command(docker),
        Engine::Remote(ssh) => {
            let digest = hash_archive(&mut file, cancel)?;
            file.rewind()?;
            let script = verified_load_script(&docker, &digest);
            super::remote_binary_command(ssh, &script)
        }
    };
    run(command, Stdio::from(file), None, cancel, timeout)
}

fn export(
    engine: &Engine,
    path: &Path,
    id: &str,
    reference: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> io::Result<Output> {
    if path.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "An archive already exists at that path.",
        ));
    }
    super::images::validate_id(id).map_err(invalid)?;
    if reference != id && !valid_reference(reference) {
        return Err(invalid("Select a valid image tag or ID."));
    }
    let info = super::images::inspect_image(engine, reference).map_err(invalid)?;
    if info["Id"].as_str() != Some(id) {
        return Err(invalid(
            "The selected image changed. Refresh and review it again.",
        ));
    }
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let archive = tempfile::NamedTempFile::new_in(parent)?;
    let docker = DockerCommand::new(engine.target(), "image").args(["save", "--", reference]);
    let command = match engine {
        Engine::Local(_) => engine.command(docker),
        Engine::Remote(ssh) => {
            super::remote_binary_command(ssh, &super::remote_docker_command(&docker))
        }
    };
    let output = run(
        command,
        Stdio::null(),
        Some(archive.as_file()),
        cancel,
        timeout,
    )?;
    if output.status.success() {
        if archive.as_file().metadata()?.len() == 0 {
            return Err(invalid("Docker returned an empty image archive."));
        }
        archive.as_file().sync_all()?;
        if cancel.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        persist(archive, path)?;
    }
    Ok(output)
}

fn persist(archive: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    archive
        .persist_noclobber(path)
        .map(|_| ())
        .map_err(|error| {
            if error.error.kind() == io::ErrorKind::AlreadyExists {
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "An archive already exists at that path.",
                )
            } else {
                error.error
            }
        })
}

fn hash_archive(file: &mut File, cancel: &AtomicBool) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn verified_load_script(docker: &DockerCommand, digest: &str) -> String {
    format!(
        r#"unset {}
umask 077
stage=$(mktemp -d "${{TMPDIR:-/tmp}}/server-launcher-image.XXXXXXXX") || exit 1
trap 'rm -f -- "$stage/archive.tar"; rmdir -- "$stage"' 0
trap 'exit 125' HUP INT TERM
cat > "$stage/archive.tar" || exit 1
actual=$(sha256sum -- "$stage/archive.tar") || exit 1
if [ "${{actual%% *}}" != {} ]; then
    printf '%s\n' 'Image archive checksum did not match.' >&2
    exit 1
fi
{} --input "$stage/archive.tar"
"#,
        super::CLEARED_DOCKER_ENV.join(" "),
        super::quote_posix(digest),
        docker.to_posix_shell()
    )
}

fn run(
    mut command: Command,
    stdin: Stdio,
    archive: Option<&File>,
    cancel: &AtomicBool,
    timeout: Duration,
) -> io::Result<Output> {
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    command
        .stdin(stdin)
        .stdout(Stdio::from(archive.unwrap_or(&stdout).try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?));
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    if cancel.load(Ordering::Acquire) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut child = command.spawn()?;
    drop(command);
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !cancel.load(Ordering::Acquire) && start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => {
                super::stop_stream(&mut child);
                return Err(result
                    .err()
                    .unwrap_or_else(|| io::ErrorKind::TimedOut.into()));
            }
        }
    };
    fn tail(mut file: File) -> io::Result<Vec<u8>> {
        let length = file.metadata()?.len();
        file.seek(io::SeekFrom::Start(length.saturating_sub(64 * 1024)))?;
        let mut bytes = Vec::new();
        file.take(64 * 1024).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    Ok(Output {
        status,
        stdout: tail(stdout)?,
        stderr: tail(stderr)?,
    })
}

fn invalid(error: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_archive_is_not_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.tar");
        std::fs::write(&path, b"existing").unwrap();
        let incoming = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
        assert_eq!(
            persist(incoming, &path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(path).unwrap(), b"existing");
    }

    #[test]
    fn remote_load_checks_the_staged_bytes_before_dispatch() {
        let target = super::super::EngineTarget::endpoint("unix:///var/run/docker.sock").unwrap();
        let script =
            verified_load_script(&DockerCommand::new(&target, "image").arg("load"), "digest");
        assert!(script.find("sha256sum").unwrap() < script.find("'load'").unwrap());
        assert!(script.contains("trap 'rm -f --"));
    }
}
