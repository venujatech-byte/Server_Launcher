//! Open an interactive terminal on the selected container and engine.

use crate::docker::{valid_container_id, DockerCommand, Engine, EngineTarget};
use egui::{RichText, Ui};

pub fn render(
    ui: &mut Ui,
    engine: &Engine,
    engine_name: &str,
    selected: Option<&serde_json::Value>,
    stale: bool,
    error: &mut Option<String>,
) {
    let Some(info) = selected else {
        ui.label("Select a running container to open its shell.");
        return;
    };
    let id = info["Id"].as_str().unwrap_or_default();
    let name = info["Name"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches('/');
    let running = info["State"]["Status"].as_str() == Some("running");
    ui.label(RichText::new(format!("{name} · {engine_name}")).color(crate::docker::page::theme(ui).text_muted));
    let blocked = if stale {
        Some("Refresh the engine connection before opening a shell.")
    } else if !running || !valid_container_id(id) {
        Some("A shell is available for running containers.")
    } else {
        None
    };
    if ui
        .add_enabled(
            blocked.is_none(),
            egui::Button::new("Open shell in terminal"),
        )
        .on_disabled_hover_text(blocked.unwrap_or_default())
        .clicked()
    {
        *error = open(engine, id).err();
    }
    if let Some(reason) = blocked {
        ui.label(reason);
    }
    if let Some(error) = error {
        ui.colored_label(crate::docker::page::theme(ui).danger, error);
    }
}

fn shell_command(target: &EngineTarget, id: &str) -> Result<DockerCommand, String> {
    if !valid_container_id(id) {
        return Err("Docker returned an invalid container ID.".into());
    }
    Ok(DockerCommand::new(target, "container").args(["exec", "-it", "--", id, "/bin/sh"]))
}

fn open(engine: &Engine, id: &str) -> Result<(), String> {
    let docker = shell_command(engine.target(), id)?;
    match engine {
        Engine::Local(_) => open_local(docker),
        Engine::Remote(engine) => crate::remote::launch_external_ssh_command(
            &engine.host,
            &format!("unset {}; exec {}", crate::docker::CLEARED_DOCKER_ENV.join(" "), docker.shell_command(true)),
        ),
    }
}

#[cfg(windows)]
fn open_local(docker: DockerCommand) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let child = docker
        .to_command()
        .creation_flags(0x10)
        .spawn()
        .map_err(|error| format!("Could not open the Docker console: {error}"))?;
    reap(child);
    Ok(())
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
    if docker.access != crate::docker::sudo::Access::Direct {
        command.arg("sudo");
        if docker.access == crate::docker::sudo::Access::Sudo {
            command.arg("-n");
        }
        command.arg("--");
    }
    let child = command
        .arg("docker")
        .args(docker.argv())
        .spawn()
        .map_err(|error| format!("Could not open the Docker terminal: {error}"))?;
    reap(child);
    Ok(())
}

fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_uses_the_explicit_target_and_full_container_id() {
        let target = EngineTarget::new("fixture").unwrap();
        assert!(shell_command(&target, "--privileged").is_err());
        let id = "a".repeat(64);
        assert_eq!(
            shell_command(&target, &id).unwrap().argv(),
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
    }
}
