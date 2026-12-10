//! Resolve the selected engine, check access, and turn probe failures into page states.

use crate::{
    config::SshRemoteHost,
    docker::{
        discover_local_engine, engine_block_reason, Engine, LocalEngineDiscovery,
        ProbeFailure, SshDockerFailure, SshEngine,
        sudo::{Access, Secret},
    },
};
use crate::docker::ssh_engine::{QuerySession, RemoteStatus, STATUS_FORMAT};

pub(super) enum Connection {
    Online(String, Engine),
    Blocked(String),
    Unavailable(&'static str, String),
    SocketDenied,
    SudoPassword(String),
}

#[derive(Default)]
pub(super) struct AccessCheck {
    pub(super) password: Option<Secret>,
    pub(super) previously_required: bool,
}

pub(super) fn check_access(
    local: bool,
    host: Option<SshRemoteHost>,
    check: AccessCheck,
    query: QuerySession,
) -> (Connection, bool) {
    if local {
        return probe_access(cfg!(unix), check, local_connection);
    }
    let Some(host) = host else {
        return (
            Connection::Unavailable("Host unavailable", "Select a saved SSH host or This PC.".into()),
            check.previously_required,
        );
    };
    match SshEngine::discover(host, query) {
        Ok((engine, direct)) => {
            let mut direct = Some(direct);
            probe_access(true, check, |access| remote_connection(engine.clone(), access, direct.take()))
        }
        Err(error) => (remote_failure(error, &Access::Direct), check.previously_required),
    }
}

pub(super) fn probe_access(
    use_sudo: bool,
    check: AccessCheck,
    mut discover: impl FnMut(Access) -> Connection,
) -> (Connection, bool) {
    // A remembered preference never substitutes for verifying access to the selected socket.
    let direct = discover(Access::Direct);
    if !use_sudo || !matches!(direct, Connection::SocketDenied) {
        let required = check.previously_required && !matches!(direct, Connection::Online(..));
        return (direct, required);
    }

    let elevated = discover(check.password.map_or(Access::Sudo, Access::Password));
    (elevated, true)
}

fn access_failure(failure: ProbeFailure, access: &Access) -> Connection {
    match failure {
        ProbeFailure::PermissionDenied(message)
            if *access == Access::Direct && crate::docker::sudo::socket_denied(&message) =>
        {
            Connection::SocketDenied
        }
        ProbeFailure::CommandFailed(message) | ProbeFailure::PermissionDenied(message)
            if *access != Access::Direct && crate::systemd::needs_sudo_password(&message) =>
        {
            let message = if matches!(access, Access::Password(_)) {
                "Sudo did not accept the password. Try again."
            } else {
                "This account needs sudo to access Docker. Enter its sudo password."
            };
            Connection::SudoPassword(message.into())
        }
        ProbeFailure::CliMissing if *access != Access::Direct => Connection::Unavailable(
            "Sudo unavailable",
            "The elevated command could not find sudo or Docker on this machine.".into(),
        ),
        ProbeFailure::PermissionDenied(message) if *access != Access::Direct => {
            Connection::Unavailable("Sudo denied", message)
        }
        other => show_failure(other),
    }
}

pub(in crate::docker) fn discover_build_engine(
    host: Option<SshRemoteHost>,
    password: Option<Secret>,
    query: QuerySession,
) -> Result<Engine, String> {
    let (connection, _) = check_access(
        host.is_none(),
        host,
        AccessCheck { password, previously_required: false },
        query,
    );
    match connection {
        Connection::Online(_, engine) => Ok(engine),
        Connection::Blocked(reason) | Connection::Unavailable(_, reason) => Err(reason),
        Connection::SocketDenied => Err("The account cannot access the Docker socket.".into()),
        Connection::SudoPassword(_) => Err("Open Docker on the build machine and enter its sudo password, then retry the build review.".into()),
    }
}

pub(super) fn show_failure(failure: ProbeFailure) -> Connection {
    match failure {
        ProbeFailure::CliMissing => Connection::Unavailable(
            "Docker CLI missing",
            "Install the Docker CLI on the selected machine, then refresh.".into(),
        ),
        ProbeFailure::PermissionDenied(_) => Connection::Unavailable(
            "Permission denied",
            "The selected account cannot access the Docker socket.".into(),
        ),
        ProbeFailure::DaemonUnavailable(_) => Connection::Unavailable(
            "Engine unavailable",
            "Start Docker on the selected machine, then refresh.".into(),
        ),
        ProbeFailure::OutputLimit => Connection::Unavailable(
            "Docker output limit",
            crate::docker::discovery::OUTPUT_LIMIT_MESSAGE.into(),
        ),
        ProbeFailure::CommandFailed(message) => Connection::Unavailable("Probe failed", message),
    }
}

fn local_connection(access: Access) -> Connection {
    match discover_local_engine(access.clone()) {
        LocalEngineDiscovery::Online(info) => {
            let root = match info.rootless {
                Some(true) => "rootless",
                Some(false) => "rootful",
                None => "root mode unavailable",
            };
            let sudo = if access == Access::Direct { "" } else { " · sudo" };
            Connection::Online(
                format!("Docker {} · context {} · {}/{} · {root}{sudo}",
                    info.docker_version, info.context_name, info.os, info.architecture),
                Engine::Local(info.target),
            )
        }
        LocalEngineDiscovery::Blocked(reason) => Connection::Blocked(reason),
        LocalEngineDiscovery::Unavailable(failure) => access_failure(failure, &access),
    }
}

fn remote_connection(mut engine: SshEngine, access: Access, direct: Option<RemoteStatus>) -> Connection {
    engine.endpoint.access = access.clone();
    let probe = direct.unwrap_or_else(|| engine.probe("info", &["--format", STATUS_FORMAT])
        .and_then(|output| crate::docker::parse_json_output(&output).map_err(SshDockerFailure::Docker)));
    match probe {
        Ok(info) => {
            let os = info["OSType"].as_str().unwrap_or_default();
            if let Some(reason) = engine_block_reason(os) {
                return Connection::Blocked(reason.into());
            }
            let root =
                info["SecurityOptions"]
                    .as_array()
                    .map_or("root mode unavailable", |options| {
                        if options
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .any(|value| value.contains("rootless"))
                        {
                            "rootless"
                        } else {
                            "rootful"
                        }
                    });
            let sudo = if access == Access::Direct { "" } else { " · sudo" };
            Connection::Online(
                format!(
                    "Docker {} · {} · {os}/{} · {root}{sudo}",
                    info["ServerVersion"].as_str().unwrap_or("unknown"),
                    engine.endpoint.context(),
                    info["Architecture"].as_str().unwrap_or("unknown"),
                ),
                Engine::Remote(engine),
            )
        }
        Err(error) => remote_failure(error, &access),
    }
}

fn remote_failure(error: SshDockerFailure, access: &Access) -> Connection {
    match error {
        SshDockerFailure::Docker(failure) => access_failure(failure, access),
        SshDockerFailure::Transport(message) => Connection::Unavailable("SSH unavailable", message),
    }
}

use super::DockerPage;
use egui::Ui;
use std::sync::mpsc;
use zeroize::Zeroize;

impl DockerPage {
    // Discard outstanding results for the old target before starting a new probe.
    pub(super) fn refresh(&mut self, ui: &Ui, selected: &str, host: Option<&SshRemoteHost>) {
        self.sudo_prompt = false;
        self.sudo_input.zeroize();
        self.stop_events();
        self.lifecycle.clear_review();
        let local = selected == "local";
        let query = self.ssh_query(host);
        let host = host.cloned();
        let check = AccessCheck {
            password: self.sudo_passwords.get(&self.target).cloned(),
            previously_required: self.sudo_hosts.contains(&host.as_ref().map_or_else(|| selected.into(), crate::ssh_credentials::binding)),
        };
        let ctx = ui.ctx().clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let worker = std::thread::Builder::new()
            .name("docker-discovery".into())
            .spawn(move || {
                let result = check_access(local, host, check, query);
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        if worker.is_err() {
            ui.ctx().request_repaint();
        }
    }
}
