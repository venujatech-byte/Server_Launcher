//! Detect the target platform and execute only the commands shown in the approved plan.

use crate::{
    config::SshRemoteHost,
    docker::{discovery::output_text, quote_posix, ssh_engine::build_docker_binary_ssh_command},
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::{
    process::{Command, Output},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use zeroize::Zeroizing;

mod cli;
mod engine;
mod scan;

use cli::{APT_REPO, STATIC_CLI, WINDOWS_VERIFY, WINGET_INSTALL};
pub(super) use scan::scan;

#[derive(Clone)]
pub(super) struct Target(pub(super) Option<SshRemoteHost>);

impl Target {
    pub(super) fn new(host: Option<&SshRemoteHost>) -> Self {
        Self(host.cloned().map(|mut host| {
            host.remote_cwd.clear();
            host.strict_host_key = true;
            host
        }))
    }

    fn command(
        &self,
        windows: bool,
        script: &str,
        privilege: Privilege,
        password: bool,
    ) -> Command {
        let args = if windows {
            let encoded = STANDARD.encode(
                script
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            );
            vec![
                "powershell.exe".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-EncodedCommand".into(),
                encoded,
            ]
        } else {
            unix_args(script, privilege, password)
        };
        if let Some(host) = &self.0 {
            let command = if windows {
                args.join(" ")
            } else {
                args.iter()
                    .map(|arg| quote_posix(arg))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            build_docker_binary_ssh_command(host, &command)
        } else {
            let mut command = Command::new(&args[0]);
            command.args(&args[1..]);
            #[cfg(windows)]
            crate::commands::hide_console(&mut command);
            command
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Privilege {
    #[default]
    Direct,
    Sudo,
    Doas,
}

fn unix_args(script: &str, privilege: Privilege, password: bool) -> Vec<String> {
    let mut args = match (privilege, password) {
        (Privilege::Sudo, true) => vec!["sudo", "-S", "-p", "", "--"],
        (Privilege::Sudo, false) => vec!["sudo", "-n", "--"],
        (Privilege::Doas, _) => vec!["doas", "-n", "--"],
        (Privilege::Direct, _) => vec![],
    };
    args.extend(["sh", "-ec", script]);
    args.into_iter().map(str::to_owned).collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Facts {
    pub(super) windows: bool,
    pub(super) id: String,
    pub(super) version: String,
    pub(super) name: String,
    pub(super) arch: String,
    pub(super) manager: String,
    pub(super) installed: bool,
    init: String,
    product_type: Option<u32>,
    windows_build: Option<u32>,
    engine_installed: bool,
    engine_binary: bool,
    engine_running: bool,
    privilege: Option<Privilege>,
    archive_tools: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Step {
    title: &'static str,
    script: &'static str,
    elevated: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Mode {
    #[default]
    Engine,
    Cli,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Plan {
    pub(super) mode: Mode,
    remote: bool,
    pub(super) method: &'static str,
    pub(super) action: &'static str,
    pub(super) note: &'static str,
    windows: bool,
    privilege: Privilege,
    steps: Vec<Step>,
}

impl Plan {
    pub(super) fn build(facts: &Facts, mode: Mode, remote: bool) -> Result<Self, &'static str> {
        if mode == Mode::Engine {
            return engine::plan(facts, remote);
        }
        if facts.installed {
            return Err("The target can already find Docker. Refresh the connection.");
        }
        let mut plan = Self {
            mode, remote, method: "", action: "Install Docker CLI", note: "Installs the Docker CLI. Container management also needs a reachable Docker Engine.",
            windows: facts.windows, privilege: Privilege::Direct, steps: Vec::new(),
        };
        if facts.windows {
            if !facts.arch.eq_ignore_ascii_case("amd64") && !facts.arch.eq_ignore_ascii_case("x64")
            {
                return Err("This Windows architecture requires manual installation.");
            }
            if facts.manager != "winget" {
                return Err("WinGet is unavailable on this Windows target. Use Docker’s manual installation instructions.");
            }
            plan.method = "WinGet · Docker.DockerCLI";
            plan.steps.push(Step {
                title: "Install Docker CLI with WinGet",
                script: WINGET_INSTALL,
                elevated: false,
            });
            plan.steps.push(Step {
                title: "Verify Docker CLI",
                script: WINDOWS_VERIFY,
                elevated: false,
            });
            return Ok(plan);
        }
        plan.privilege = facts.privilege.ok_or(
            "Installation requires root, sudo, or noninteractive doas on this Linux target.",
        )?;
        let package = |title, script| Step {
            title,
            script,
            elevated: true,
        };
        match (facts.id.as_str(), facts.manager.as_str()) {
            ("ubuntu" | "debian", "apt-get") => {
                plan.method = "APT · docker-ce-cli";
                plan.steps.extend([
                    package("Refresh APT indexes", "apt-get update"),
                    package("Configure Docker’s signed APT source if needed", APT_REPO),
                    package("Install Docker CLI", "apt-get update\nDEBIAN_FRONTEND=noninteractive apt-get install -y --no-remove docker-ce-cli"),
                ]);
            }
            ("fedora", "dnf") => {
                plan.method = "Fedora · docker-cli";
                plan.steps.push(package("Install Docker CLI", "dnf -y install docker-cli"));
            }
            ("alpine", "apk") => {
                plan.method = "Alpine · docker-cli";
                plan.steps.extend([
                    package("Refresh APK indexes", "apk update"),
                    package("Install Docker CLI", "apk add docker-cli"),
                ]);
            }
            _ if matches!(facts.arch.as_str(), "x86_64" | "aarch64") && facts.archive_tools => {
                plan.method = "Docker standalone CLI · 29.10.2";
                plan.note = "Installs a checksum-verified CLI in /usr/local/bin. This binary needs manual updates and requires a reachable Docker Engine.";
                plan.steps.push(package("Download, verify, and install Docker CLI", STATIC_CLI));
            }
            _ => return Err("This Linux target needs manual installation. The standalone installer requires x86-64 or ARM64 and the archive tools."),
        }
        plan.steps.push(Step {
            title: "Verify Docker CLI",
            script: "docker --version",
            elevated: false,
        });
        Ok(plan)
    }

    pub(super) fn accepts_password(&self) -> bool {
        self.privilege == Privilege::Sudo
    }

    pub(super) fn count(&self) -> usize {
        self.steps.len()
    }

    pub(super) fn commands(
        &self,
        password: bool,
    ) -> impl Iterator<Item = (&'static str, String)> + '_ {
        self.steps.iter().map(move |step| {
            let command = if self.windows {
                step.script.trim().to_owned()
            } else {
                let privilege = if step.elevated {
                    self.privilege
                } else {
                    Privilege::Direct
                };
                unix_args(step.script.trim(), privilege, password)
                    .iter()
                    .map(|arg| quote_posix(arg))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            (step.title, command)
        })
    }
}

pub(super) enum Progress {
    Step(usize, &'static str),
    Output(String),
}

pub(super) fn install(
    target: &Target,
    reviewed: &Facts,
    plan: &Plan,
    password: Zeroizing<String>,
    cancel: &AtomicBool,
    mut emit: impl FnMut(Progress),
) -> Result<(), String> {
    if password.contains(['\0', '\r', '\n']) {
        return Err("Enter a single-line sudo password.".into());
    }
    let current = scan(target, cancel)?;
    if &current != reviewed || Plan::build(&current, plan.mode, plan.remote).as_ref() != Ok(plan) {
        return Err("The target changed since the review. Scan it again before installing.".into());
    }
    for (index, step) in plan.steps.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err(format!(
                "Stopped after {index} completed step(s). Scan again before retrying."
            ));
        }
        let privilege = if step.elevated {
            plan.privilege
        } else {
            Privilege::Direct
        };
        let mut input = Zeroizing::new(Vec::new());
        if privilege == Privilege::Sudo && !password.is_empty() {
            input.extend_from_slice(password.as_bytes());
            input.push(b'\n');
        }
        emit(Progress::Step(index + 1, step.title));
        let result = crate::remote_desktop::setup::exec::stream_command(
            target.command(
                plan.windows,
                step.script.trim(),
                privilege,
                !input.is_empty(),
            ),
            Duration::from_secs(if step.elevated || plan.windows {
                600
            } else {
                30
            }),
            &input,
            (!password.is_empty()).then_some(password.as_str()),
            |line| emit(Progress::Output(line)),
        )
        .map_err(|error| format!("{} failed: {error}", step.title))?;
        if !result.status.success() {
            return Err(format!(
                "{} failed ({}). See the installation output for details.",
                step.title, result.status
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
