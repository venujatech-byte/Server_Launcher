//! Validate build settings and construct the Buildx command line.

use super::*;

impl BuildxFeatures {
    pub(in crate::docker) fn probe(engine: &Engine, cancel: &AtomicBool) -> Result<Self, String> {
        let help = engine.read("buildx", &["build", "--help"], cancel)?;
        Self::from_help(&help).ok_or_else(|| {
            "Buildx is unavailable on this machine. Install the Docker Buildx plugin.".into()
        })
    }

    pub(super) fn from_help(help: &str) -> Option<Self> {
        let usage = help.trim_start().strip_prefix("Usage:")?;
        if !usage.split_whitespace().take(3).eq(["docker", "buildx", "build"]) {
            return None;
        }
        Some(Self {
            check: help.split_whitespace().any(|option| option == "--check"),
            progress: if help.contains("rawjson") {
                "rawjson"
            } else {
                "plain"
            },
        })
    }
}

impl Default for BuildSpec {
    fn default() -> Self {
        Self {
            directory: String::new(),
            dockerfile: "Dockerfile".into(),
            tag: String::new(),
            pull: false,
            no_cache: false,
            generated: false,
            secret_id: String::new(),
            secret_file: String::new(),
            upload: false,
        }
    }
}

impl BuildSpec {
    pub(super) fn can_reopen(&self, state: JobState) -> bool {
        // The disk Dockerfile may be absent or unrelated to the temporary Dockerize recipe.
        !self.generated && matches!(state, JobState::Succeeded | JobState::Failed | JobState::Canceled)
    }

    pub(super) fn resolved_dockerfile(&self, engine: &Engine) -> Option<String> {
        let windows_paths = cfg!(windows) && (self.upload || matches!(engine, Engine::Local(_)));
        normalize_dockerfile(&self.dockerfile, windows_paths)
    }

    pub(super) fn validate(&self, engine: &Engine) -> Result<(), String> {
        let directory = self.directory.trim();
        let dockerfile = self.dockerfile.trim();
        let absolute = match engine {
            Engine::Local(_) => Path::new(directory).is_absolute(),
            Engine::Remote(_) if self.upload => Path::new(directory).is_absolute(),
            Engine::Remote(_) => directory.starts_with('/'),
        };
        if !absolute || directory.chars().any(char::is_control) {
            return Err("Enter an absolute project folder on the selected machine.".into());
        }
        if !valid_dockerfile(dockerfile) {
            return Err("Enter a Dockerfile path relative to the project folder.".into());
        }
        if !valid_reference(self.tag.trim()) || self.tag.contains('@') {
            return Err("Enter an image tag such as my-app:dev.".into());
        }
        if !self.secret_id.trim().is_empty() || !self.secret_file.trim().is_empty() {
            let id = self.secret_id.trim();
            let file = self.secret_file.trim();
            let absolute = match engine {
                Engine::Local(_) => Path::new(file).is_absolute(),
                Engine::Remote(_) => file.starts_with('/'),
            };
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
                || !absolute
                || file.contains([',', '"'])
                || file.chars().any(char::is_control)
            {
                return Err(
                    "Enter a BuildKit secret ID and an absolute file path on the build machine."
                        .into(),
                );
            }
        }
        Ok(())
    }

    pub(super) fn command(&self, engine: &Engine, progress: &str, check: bool) -> DockerCommand {
        self.command_base(engine, progress, check)
            .args(["--file", self.dockerfile.trim()])
    }

    pub(super) fn command_base(&self, engine: &Engine, progress: &str, check: bool) -> DockerCommand {
        let mut command = DockerCommand::new(engine.target(), "buildx").args([
            "build",
            "--builder",
            "default",
            "--progress",
            progress,
            "--tag",
            self.tag.trim(),
        ]);
        if self.pull {
            command = command.arg("--pull");
        }
        if self.no_cache {
            command = command.arg("--no-cache");
        }
        if !self.secret_file.trim().is_empty() {
            command = command.arg("--secret").arg(format!(
                "id={},src={}",
                self.secret_id.trim(),
                self.secret_file.trim()
            ));
        }
        command.arg(if check { "--check" } else { "--load" })
    }
}

pub(super) fn valid_dockerfile(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('-')
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
        && Path::new(path).file_name().is_some()
}

pub(super) fn normalize_dockerfile(path: &str, windows_paths: bool) -> Option<String> {
    let path = path.trim();
    let path = if windows_paths {
        std::borrow::Cow::Owned(path.replace('\\', "/"))
    } else {
        std::borrow::Cow::Borrowed(path)
    };
    if !valid_dockerfile(&path) {
        return None;
    }
    let normalized = Path::new(path.as_ref())
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    valid_dockerfile(&normalized).then_some(normalized)
}
