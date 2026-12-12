//! Import and export image archives without replacing existing files.

use crate::docker::{
    image_actions::valid_reference,
    jobs::{capture_job, Job, JobEngine, JobOutput, JobQueue},
    DockerCommand, Engine,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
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
    pub(in crate::docker) fn operation(&self) -> &'static str {
        match self {
            Self::Import { .. } => "import",
            Self::Export { .. } => "export",
        }
    }

    pub(in crate::docker) fn job_details(&self) -> crate::docker::jobs::JobDetails {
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
        crate::docker::jobs::JobDetails::new(
            if name.is_empty() {
                label.into()
            } else {
                format!("{label} · {name}")
            },
            crate::docker::jobs::Probe::Engine,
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

    pub fn run(self, job: &Job, timeout: Duration, policy: JobOutput) -> io::Result<Output> {
        match self {
            Self::Import { engine, path } => import(&engine, &path, job, timeout, policy),
            Self::Export {
                engine,
                path,
                id,
                reference,
            } => export(&engine, &path, &id, &reference, job, timeout, policy),
        }
    }
}

fn import(engine: &Engine, path: &Path, job: &Job, timeout: Duration, policy: JobOutput) -> io::Result<Output> {
    let mut file = open_archive(path)?;
    let docker = DockerCommand::new(engine.target(), "image").arg("load");
    let command = match engine {
        Engine::Local(_) => engine.command(docker),
        Engine::Remote(ssh) => {
            let digest = hash_archive(&mut file, job.cancel_flag())?;
            file.rewind()?;
            let script = verified_load_script(&docker, &digest);
            crate::docker::remote_binary_command(ssh, &script)
        }
    };
    capture_job(command, timeout, job, policy, Stdio::from(file), None)
}

fn open_archive(path: &Path) -> io::Result<File> {
    if !fs::metadata(path)?.is_file() {
        return Err(invalid("Choose a regular image archive file."));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A file replaced with a FIFO between inspection and open must not block the queue.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Choose a regular image archive file."));
    }
    Ok(file)
}

fn export(
    engine: &Engine,
    path: &Path,
    id: &str,
    reference: &str,
    job: &Job,
    timeout: Duration,
    policy: JobOutput,
) -> io::Result<Output> {
    if path.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "An archive already exists at that path.",
        ));
    }
    crate::docker::images::validate_id(id).map_err(invalid)?;
    if reference != id && !valid_reference(reference) {
        return Err(invalid("Select a valid image tag or ID."));
    }
    let info = crate::docker::images::inspect_image(engine, reference).map_err(invalid)?;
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
    let docker = DockerCommand::new(engine.target(), "image").args(["save", "--", id]);
    let output = capture_job(
        engine.command(docker), timeout, job, policy, Stdio::null(),
        Some(Stdio::from(archive.as_file().try_clone()?)),
    )?;
    if output.status.success() {
        if archive.as_file().metadata()?.len() == 0 {
            return Err(invalid("Docker returned an empty image archive."));
        }
        archive.as_file().sync_all()?;
        if job.cancel_requested() {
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
actual=$(sha256sum < "$stage/archive.tar") || exit 1
if [ "${{actual%% *}}" != {} ]; then
    printf '%s\n' 'Image archive checksum did not match.' >&2
    exit 1
fi
{} --input "$stage/archive.tar"
"#,
        crate::docker::CLEARED_DOCKER_ENV.join(" "),
        crate::docker::quote_posix(digest),
        docker.to_posix_shell()
    )
}

fn invalid(error: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error.into())
}

#[cfg(test)]
mod tests;
