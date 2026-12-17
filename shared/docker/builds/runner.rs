//! Run builds on the pinned engine and verify the loaded image.

use super::*;
use super::progress::run_progress;

impl Request {
    pub(in crate::docker) fn job_progress(&self) -> Arc<Mutex<Progress>> {
        Arc::clone(&self.progress)
    }

    pub(in crate::docker) fn job_details(&self) -> super::super::jobs::JobDetails {
        let tag = self.spec.tag.trim();
        let title = if self.check {
            "Check Dockerfile"
        } else {
            "Build image"
        };
        super::super::jobs::JobDetails::new(
            format!("{title} · {tag}"),
            if self.check {
                super::super::jobs::Probe::Engine
            } else {
                super::super::jobs::Probe::Image(tag.into())
            },
        )
    }

    pub fn run(self, job: &Job, timeout: Duration) -> io::Result<Output> {
        self.spec.validate(&self.engine).map_err(invalid)?;
        let features = BuildxFeatures::probe(&self.engine, job.cancel_flag()).map_err(invalid)?;
        if self.check && !features.check {
            return Err(invalid(
                "This Buildx version does not support Dockerfile checks.",
            ));
        }
        let mut output = match &self.engine {
            Engine::Local(_) => self.local(features.progress, job, timeout),
            Engine::Remote(engine) => self.remote(engine, features.progress, job, timeout),
        }?;
        if self.spec.generated && !output.status.success() && output.stderr.is_empty() {
            if let Some(log) = self.progress.lock().unwrap().job_output.as_deref() {
                output.stderr = super::progress::npm_network_hint(log).as_bytes().to_vec();
            }
        }
        Ok(output)
    }

    fn local(&self, format: &str, job: &Job, timeout: Duration) -> io::Result<Output> {
        let (preview, root, input) = if let Some(manifest) = &self.upload {
            (manifest.preview.clone(), None, Some(manifest.open()?))
        } else {
            let root = Path::new(self.spec.directory.trim()).canonicalize()?;
            let dockerfile = root.join(self.spec.dockerfile.trim()).canonicalize()?;
            if !root.is_dir() || !dockerfile.starts_with(&root) || !dockerfile.is_file() {
                return Err(invalid(
                    "The Dockerfile must be a regular file inside the selected build context.",
                ));
            }
            (
                read_preview(File::open(&dockerfile)?, PREVIEW_LIMIT)?,
                Some(root),
                None,
            )
        };
        self.progress.lock().unwrap().dockerfile = preview.into();
        let stage = tempfile::tempdir()?;
        let iid = stage.path().join("iid");
        let metadata = stage.path().join("metadata.json");
        let mut docker = self.spec.command(&self.engine, format, self.check);
        if !self.check {
            docker = docker.args([
                "--iidfile",
                path_str(&iid)?,
                "--metadata-file",
                path_str(&metadata)?,
            ]);
        }
        let mut command = self
            .engine
            .command(docker.args(["--", if input.is_some() { "-" } else { "." }]));
        if let Some(root) = root {
            command.current_dir(root);
        }
        let input = input.map(|file| self.engine.target().access.input(file)).transpose()?;
        let output = run_progress(command, input, false, &self.progress, job, timeout)?;
        if output.status.success() && !self.check {
            let iid = read_preview(File::open(iid)?, 256)?;
            let metadata = read_preview(File::open(metadata)?, PREVIEW_LIMIT)?;
            self.verify_image(iid.trim(), &metadata, job.cancel_flag())?;
        }
        Ok(output)
    }

    fn remote(
        &self,
        ssh: &super::super::SshEngine,
        format: &str,
        job: &Job,
        timeout: Duration,
    ) -> io::Result<Output> {
        let (setup, input) = if let Some(upload) = &self.upload {
            self.progress.lock().unwrap().dockerfile = Arc::from(upload.preview.as_str());
            (
                super::super::context_upload::remote_prefix(&upload.digest),
                Some(upload.open()?),
            )
        } else if let Some(review) = &self.recipe {
            // SSH builds read a live directory, which may have changed while queued.
            let directory = &self.spec.directory;
            let current = crate::docker::dockerize::detect_remote(&ssh.host, directory, job.cancel_flag())
                .map_err(invalid)?;
            review.facts.verify_remote(directory, current).map_err(invalid)?;
            let recipe = &review.recipe;
            self.progress.lock().unwrap().dockerfile = Arc::from(recipe.dockerfile.as_str());
            (
                remote_recipe_setup(directory, recipe),
                None,
            )
        } else {
            let directory = super::super::quote_posix(self.spec.directory.trim());
            let file = super::super::quote_posix(self.spec.dockerfile.trim());
            let preview =
                format!("cd -- {directory} && test -f {file} && head -c {PREVIEW_LIMIT} -- {file}");
            let command = crate::docker::ssh_engine::build_docker_binary_ssh_command(&ssh.host, &preview);
            let file_output = crate::docker::transport::capture::output(
                command,
                Duration::from_secs(15),
                Some(job.cancel_flag()),
                None,
            )?;
            if !file_output.status.success() {
                return Err(invalid(
                    "Could not read the Dockerfile on the selected SSH machine.",
                ));
            }
            self.progress.lock().unwrap().dockerfile =
                String::from_utf8_lossy(&file_output.stdout).into();
            let mut setup = format!("cd -- {directory} || exit 1\n");
            if !self.check {
                setup.push_str(
                    r#"umask 077
stage=$(mktemp -d "${TMPDIR:-/tmp}/server-launcher-build.XXXXXXXX") || exit 1
trap 'rm -f -- "$stage/iid" "$stage/metadata.json"; rmdir -- "$stage"' 0
trap 'exit 125' HUP INT TERM
"#,
                );
            }
            (setup, None)
        };
        let docker = if self.recipe.is_some() {
            format!(
                "{} --file \"$stage/Dockerfile\"",
                self.spec
                    .command_base(&self.engine, format, self.check)
                    .to_posix_shell()
            )
        } else {
            self.spec
                .command(&self.engine, format, self.check)
                .to_posix_shell()
        };
        let action = if self.check {
            format!("{docker} -- . >&2")
        } else {
            format!(
                r#"{docker} --iidfile "$stage/iid" --metadata-file "$stage/metadata.json" -- . >&2 || exit "$?"
cat -- "$stage/iid" || exit 1
printf '\n'
cat -- "$stage/metadata.json"
"#
            )
        };
        let script = format!(
            "unset {}\n{setup}{action}",
            super::super::CLEARED_DOCKER_ENV.join(" "),
        );
        let output = run_progress(
            crate::docker::ssh_engine::remote_build_command(ssh, &script),
            input.map(|file| ssh.endpoint.access.input(file)).transpose()?,
            true,
            &self.progress,
            job,
            timeout,
        )?;
        if output.status.success() && !self.check {
            let result = std::str::from_utf8(&output.stdout)
                .map_err(|_| invalid("Buildx returned unreadable image metadata."))?;
            let (iid, metadata) = result
                .split_once('\n')
                .ok_or_else(|| invalid("Buildx did not report the image ID and metadata."))?;
            self.verify_image(iid.trim(), metadata, job.cancel_flag())?;
        }
        Ok(Output {
            stdout: Vec::new(),
            stderr: remote_diagnostic(output.status.code(), self.check).as_bytes().to_vec(),
            status: output.status,
        })
    }

    fn verify_image(&self, iid: &str, metadata: &str, cancel: &AtomicBool) -> io::Result<()> {
        if cancel.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let metadata: Value = serde_json::from_str(metadata)
            .map_err(|_| invalid("Buildx did not write valid image metadata."))?;
        let expected = metadata["containerimage.config.digest"]
            .as_str()
            .unwrap_or(iid);
        super::super::images::validate_id(expected).map_err(invalid)?;
        let image = self.engine.inspect("image", self.spec.tag.trim(), cancel)
            .map_err(|_| if cancel.load(Ordering::Acquire) {
                io::Error::from(io::ErrorKind::Interrupted)
            } else {
                io::ErrorKind::NotConnected.into()
            })?;
        if image["Id"].as_str() != Some(expected) {
            return Err(invalid("The build finished, but the tag does not match its image ID on the selected engine."));
        }
        self.progress.lock().unwrap().image_id = Some(expected.into());
        Ok(())
    }
}

pub(super) fn remote_recipe_setup(directory: &str, recipe: &super::super::dockerize_templates::Recipe) -> String {
    use super::super::quote_posix;
    format!(
        r#"project={}
[ ! -L "$project" ] && cd -P -- "$project" || exit 1
case "$(pwd -P)" in /|/tmp) exit 1;; esac
umask 077
stage=$(mktemp -d /tmp/server-launcher-recipe.XXXXXXXX) || exit 1
trap 'rm -f -- "$stage/Dockerfile" "$stage/Dockerfile.dockerignore" "$stage/iid" "$stage/metadata.json"; rmdir -- "$stage"' 0
trap 'exit 125' HUP INT TERM
printf '%s' {} > "$stage/Dockerfile" || exit 1
ignore=.dockerignore
if [ -e Dockerfile.dockerignore ] || [ -L Dockerfile.dockerignore ]; then ignore=Dockerfile.dockerignore; fi
if [ -L "$ignore" ]; then exit 1; fi
if [ -e "$ignore" ]; then
    [ -f "$ignore" ] && [ "$(stat -c '%s' -- "$ignore")" -le 65536 ] || exit 1
    head -c 65536 -- "$ignore" > "$stage/Dockerfile.dockerignore" || exit 1
fi
printf '\n%s\n%s\n' {} 'Dockerfile
Dockerfile.dockerignore
.dockerignore' >> "$stage/Dockerfile.dockerignore" || exit 1
"#,
        quote_posix(directory),
        quote_posix(&recipe.dockerfile),
        quote_posix(&recipe.ignore)
    )
}

fn path_str(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| invalid("Build metadata path cannot be represented as text."))
}

fn invalid(error: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error.into())
}

pub(super) fn read_preview(file: File, limit: u64) -> io::Result<String> {
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn remote_diagnostic(code: Option<i32>, check: bool) -> &'static str {
    match (code, check) {
        (Some(255), false) => "SSH ended before the build was confirmed. Reconnect to this engine, then open Jobs and select Recheck engine state. The tag may still point to an older image. Check its ID before retrying.",
        (Some(255), true) => "SSH ended before the Dockerfile check was confirmed. Reconnect to this engine and retry the check.",
        _ => "",
    }
}

#[test]
fn interrupted_builds_offer_reconciliation_without_claiming_success() {
    let message = remote_diagnostic(Some(255), false);
    assert!(message.contains("Recheck engine state") && message.contains("older image"));
    assert!(!remote_diagnostic(Some(255), true).contains("image"));
    for code in [Some(0), Some(1), None] {
        assert!(remote_diagnostic(code, false).is_empty());
    }
}
