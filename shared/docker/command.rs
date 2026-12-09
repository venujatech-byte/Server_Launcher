//! Build explicit Docker argument vectors and clear inherited endpoint overrides.

use super::sudo;
use std::process::Command;

pub(super) const CLEARED_DOCKER_ENV: [&str; 5] = [
    "DOCKER_HOST",
    "DOCKER_CONTEXT",
    "DOCKER_TLS_VERIFY",
    "DOCKER_CERT_PATH",
    "DOCKER_CONFIG",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngineTarget {
    pub(super) option: &'static str,
    pub(super) context: String,
    pub(super) access: sudo::Access,
}

impl EngineTarget {
    pub fn new(context: impl Into<String>) -> Result<Self, &'static str> {
        let context = context.into();
        if context.trim().is_empty() {
            return Err("Docker context cannot be empty");
        }
        Ok(Self {
            option: "--context",
            context,
            access: sudo::Access::Direct,
        })
    }

    pub fn endpoint(endpoint: impl Into<String>) -> Result<Self, &'static str> {
        let endpoint = endpoint.into();
        if endpoint.trim().is_empty() {
            return Err("Docker endpoint cannot be empty");
        }
        Ok(Self {
            option: "--host",
            context: endpoint,
            access: sudo::Access::Direct,
        })
    }

    pub fn context(&self) -> &str {
        &self.context
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DockerCommand {
    args: Vec<String>,
    pub(super) access: sudo::Access,
}

impl DockerCommand {
    pub fn new(target: &EngineTarget, operation: impl Into<String>) -> Self {
        Self {
            access: target.access.clone(),
            args: vec![
                target.option.into(),
                target.context.clone(),
                operation.into(),
            ],
        }
    }

    pub fn arg(mut self, value: impl Into<String>) -> Self {
        self.args.push(value.into());
        self
    }

    pub fn args(mut self, values: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.args.extend(values.into_iter().map(Into::into));
        self
    }

    pub fn argv(&self) -> &[String] {
        &self.args
    }

    pub fn to_command(&self) -> Command {
        let mut command = self.access.local_command();
        command.args(&self.args);
        for name in CLEARED_DOCKER_ENV {
            command.env_remove(name);
        }
        command
    }

    pub fn to_posix_shell(&self) -> String {
        self.shell_command(false)
    }

    pub(super) fn shell_command(&self, interactive: bool) -> String {
        let args = self.args.iter().map(|arg| quote_posix(arg)).collect::<Vec<_>>().join(" ");
        format!("{}'docker' {}", self.access.shell_prefix(interactive), args)
    }
}

pub fn quote_posix(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
