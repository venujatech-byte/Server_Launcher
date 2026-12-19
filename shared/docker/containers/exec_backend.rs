//! Opens and reaps the terminal for a pinned container shell.

use crate::docker::{valid_container_id, DockerCommand, Engine, EngineTarget};
use std::{sync::atomic::AtomicBool, time::Duration};

pub(super) fn exec_command(
    target: &EngineTarget,
    id: &str,
    user: &str,
    directory: &str,
    shell: &str,
    command: Option<&str>,
) -> Result<DockerCommand, String> {
    if !valid_container_id(id) {
        return Err("Docker returned an invalid container ID.".into());
    }
    if user.contains(['\0', '\n', '\r']) || directory.contains(['\0', '\n', '\r']) {
        return Err("Enter a single-line user and working directory.".into());
    }
    if command.is_some_and(|command| command.contains('\0')) {
        return Err("Commands cannot contain NUL characters.".into());
    }
    let mut docker = DockerCommand::new(target, "container").arg("exec");
    if command.is_none() {
        docker = docker.arg("-it");
    }
    if !user.is_empty() {
        docker = docker.args(["--user", user]);
    }
    if !directory.is_empty() {
        docker = docker.args(["--workdir", directory]);
    }
    docker = docker.args(["--", id, shell]);
    if let Some(command) = command {
        docker = docker.args(["-c", command]);
    }
    Ok(docker)
}

pub(super) fn open(engine: &Engine, docker: DockerCommand) -> Result<(), String> {
    match engine {
        Engine::Local(_) => open_local(docker),
        Engine::Remote(engine) => crate::remote::launch_external_ssh_command(
            &engine.host,
            &format!(
                "unset {}; exec {}",
                crate::docker::CLEARED_DOCKER_ENV.join(" "),
                docker.shell_command(true)
            ),
        ),
    }
}

pub(super) fn run(
    engine: Engine,
    docker: DockerCommand,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let output = crate::docker::transport::capture::output(
        engine.command(docker),
        Duration::from_secs(30),
        Some(cancel),
        None,
    )
    .map_err(|error| format!("Could not capture the command result: {error}"))?;
    let mut text = format!("{}\n", output.status);
    for bytes in [&output.stdout, &output.stderr] {
        if !bytes.is_empty() {
            text.push('\n');
            text.extend(
                String::from_utf8_lossy(bytes)
                    .chars()
                    .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t')),
            );
        }
    }
    if text.len() > 64 * 1024 {
        text.truncate(text.floor_char_boundary(64 * 1024));
        text.push_str("\n[Output truncated]");
    }
    Ok(text)
}

#[cfg(windows)]
fn open_local(docker: DockerCommand) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let mut command = docker.to_command();
    command.creation_flags(0x10);
    launch_terminal(command, "console")
}

#[cfg(not(windows))]
fn open_local(docker: DockerCommand) -> Result<(), String> {
    let (terminal, prefix) = crate::service::find_terminal().ok_or_else(|| {
        "Install a supported terminal emulator to open a container shell.".to_owned()
    })?;
    let mut command = std::process::Command::new(terminal);
    command.args(prefix).arg("env");
    for name in crate::docker::CLEARED_DOCKER_ENV {
        command.args(["-u", name]);
    }
    if docker.access == crate::docker::sudo::Access::Polkit {
        command.args(["/usr/bin/pkexec", "--disable-internal-agent", "/usr/bin/docker"]).args(docker.argv());
        return launch_terminal(command, "terminal");
    }
    if docker.access != crate::docker::sudo::Access::Direct {
        command.arg("sudo");
        if docker.access == crate::docker::sudo::Access::Sudo {
            command.arg("-n");
        }
        command.arg("--");
    }
    command.arg("docker").args(docker.argv());
    launch_terminal(command, "terminal")
}

fn launch_terminal(mut command: std::process::Command, kind: &str) -> Result<(), String> {
    // Start the waiter first so a thread allocation failure cannot orphan a terminal.
    let (send, started) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("docker-terminal".into()).spawn(move || {
        let mut child = command.spawn();
        drop(command);
        let _ = send.send(child.as_ref().map(|_| ()).map_err(ToString::to_string));
        if let Ok(child) = &mut child {
            let _ = child.wait();
        }
    }).map_err(|error| format!("Could not monitor the Docker {kind}: {error}"))?;
    started.recv().map_err(|_| "Terminal worker stopped before reporting startup.")?
        .map_err(|error| format!("Could not open the Docker {kind}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_reports_launch_failure_to_the_caller() {
        let missing = std::process::Command::new("invalid\0terminal");
        assert!(launch_terminal(missing, "terminal").unwrap_err().starts_with("Could not open the Docker terminal:"));
    }

    #[test]
    fn exec_uses_the_explicit_target_and_full_container_id() {
        let target = EngineTarget::new("fixture").unwrap();
        assert!(exec_command(&target, "--privileged", "", "", "/bin/sh", None).is_err());
        let id = "a".repeat(64);
        assert_eq!(
            exec_command(&target, &id, "", "", "/bin/sh", None)
                .unwrap()
                .argv(),
            [
                "--context",
                "fixture",
                "container",
                "exec",
                "-it",
                "--",
                &id,
                "/bin/sh"
            ]
        );
        let command = "printf '%s' 'two words'";
        assert_eq!(
            &exec_command(
                &target,
                &id,
                "1000",
                "/app data",
                "/bin/bash",
                Some(command)
            )
            .unwrap()
            .argv()[4..],
            [
                "--user",
                "1000",
                "--workdir",
                "/app data",
                "--",
                &id,
                "/bin/bash",
                "-c",
                command
            ]
        );
    }
}
