//! Resolve the selected engine, check access, and turn probe failures into page states.

use crate::{
    config::SshRemoteHost,
    docker::{
        discover_local_engine, engine_block_reason, Engine, LocalEngineDiscovery,
        ProbeFailure, SshDockerFailure, SshEngine,
        sudo::{Access, Secret},
    },
};
use crate::docker::ssh_engine::{QuerySession, RemoteStatus, READ_TIMEOUT_MESSAGE, REMOTE_STATUS_FORMAT, SSH_START_TIMEOUT_MESSAGE};

pub(super) enum Connection {
    Online(String, Engine),
    Blocked(String),
    Unavailable(&'static str, String),
    SocketDenied,
    CliMissing,
    SudoPassword(String),
}

#[derive(Default)]
pub(super) struct AccessCheck {
    pub(super) password: Option<Secret>,
    pub(super) previously_required: bool,
    pub(super) system_authorized: bool,
}

pub(super) fn check_access(
    local: bool,
    host: Option<SshRemoteHost>,
    check: AccessCheck,
    query: QuerySession,
    cancel: &AtomicBool,
) -> (Connection, bool) {
    if cancel.load(Ordering::Acquire) {
        return (Connection::Unavailable("Probe canceled", "Docker discovery canceled.".into()), check.previously_required);
    }
    if local {
        return probe_access(cfg!(unix), check, |access| local_connection(access, cancel));
    }
    let Some(host) = host else {
        return (
            Connection::Unavailable("Host unavailable", "Select a saved SSH host or This PC.".into()),
            check.previously_required,
        );
    };
    match SshEngine::discover(host, query, cancel) {
        Ok((engine, direct)) => {
            let mut direct = Some(direct);
            probe_access(true, check, |access| remote_connection(engine.clone(), access, direct.take(), cancel))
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

    let access = if check.system_authorized { Access::Polkit } else { check.password.map_or(Access::Sudo, Access::Password) };
    let elevated = discover(access);
    (elevated, true)
}

fn access_failure(failure: ProbeFailure, access: &Access) -> Connection {
    if *access == Access::Polkit && matches!(&failure, ProbeFailure::CommandFailed(_) | ProbeFailure::PermissionDenied(_)) {
        return Connection::SudoPassword("System authorization was canceled, expired or failed. Grant access again.".into());
    }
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
    system_authorized: bool,
    query: QuerySession,
    cancel: &AtomicBool,
) -> Result<Engine, String> {
    let (connection, _) = check_access(
        host.is_none(),
        host,
        AccessCheck { password, previously_required: false, system_authorized },
        query,
        cancel,
    );
    match connection {
        Connection::Online(_, engine) => Ok(engine),
        Connection::Blocked(reason) | Connection::Unavailable(_, reason) => Err(reason),
        Connection::SocketDenied => Err("The account cannot access the Docker socket.".into()),
        Connection::CliMissing => Err("Open Docker on the build machine to install the Docker CLI.".into()),
        Connection::SudoPassword(_) => Err("Open Docker on the build machine and grant sudo access, then retry the build review.".into()),
    }
}

pub(super) fn show_failure(failure: ProbeFailure) -> Connection {
    match failure {
        ProbeFailure::CliMissing => Connection::CliMissing,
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

fn local_connection(access: Access, cancel: &AtomicBool) -> Connection {
    match discover_local_engine(access.clone(), cancel) {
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

fn remote_platform(info: &serde_json::Value) -> Option<std::sync::Arc<(String, String)>> {
    let os = info["OSType"].as_str()?;
    let arch = info["Architecture"].as_str()?;
    (os == "linux" && !arch.is_empty() && arch != "unknown")
        .then(|| std::sync::Arc::new((os.into(), arch.into())))
}

fn remote_connection(mut engine: SshEngine, access: Access, direct: Option<RemoteStatus>, cancel: &AtomicBool) -> Connection {
    engine.endpoint.access = access.clone();
    let probe = direct.unwrap_or_else(|| engine.probe_with_cancel("version", &["--format", REMOTE_STATUS_FORMAT], Some(cancel))
        .and_then(|output| crate::docker::parse_json_output(&output).map_err(SshDockerFailure::Docker)));
    match probe {
        Ok(info) => {
            engine.platform = remote_platform(&info);
            let os = info["OSType"].as_str().unwrap_or_default();
            if let Some(reason) = engine_block_reason(os) {
                return Connection::Blocked(reason.into());
            }
            let sudo = if access == Access::Direct { "" } else { " · sudo" };
            Connection::Online(
                format!(
                    "Docker {} · {} · {os}/{}{sudo}",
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
        SshDockerFailure::StartupTimeout => Connection::Unavailable("SSH unavailable", SSH_START_TIMEOUT_MESSAGE.into()),
        SshDockerFailure::ReadTimeout => Connection::Unavailable("Docker read timed out", READ_TIMEOUT_MESSAGE.into()),
    }
}

use super::DockerPage;
use egui::Ui;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};

pub(super) struct PendingProbe {
    pub(super) result: mpsc::Receiver<(Connection, bool)>,
    pub(super) cancel: Arc<AtomicBool>,
}

impl Drop for PendingProbe {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl DockerPage {
    pub(crate) fn take_ssh_refresh(&mut self) -> Option<String> {
        self.ssh_refresh.take()
    }

    pub(crate) fn reconnect_ssh(&mut self, host: &SshRemoteHost) {
        let key = crate::docker::ssh_engine::profile_binding(host);
        // Existing readers keep their own handle until canceled. Discovery gets a new socket.
        self.ssh_queries.remove(&key);
        if self.target == key {
            self.recheck = true;
        }
    }

    // Discard outstanding results for the old target before starting a new probe.
    pub(super) fn refresh(&mut self, ui: &Ui, selected: &str, host: Option<&SshRemoteHost>) {
        self.pause_workspace();
        self.recheck = false;
        let local = selected == "local";
        let query = self.ssh_query(host);
        let host = host.cloned();
        let check = AccessCheck {
            password: self.sudo_passwords.get(&self.target).cloned(),
            system_authorized: local && self.local_polkit,
            previously_required: self.sudo_hosts.contains(&host.as_ref().map_or_else(|| selected.into(), crate::ssh_credentials::binding)),
        };
        let ctx = ui.ctx().clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.pending = Some(PendingProbe { result: rx, cancel: Arc::clone(&cancel) });
        let worker = std::thread::Builder::new()
            .name("docker-discovery".into())
            .spawn(move || {
                let result = check_access(local, host, check, query, &cancel);
                if tx.send(result).is_ok() {
                    ctx.request_repaint();
                }
            });
        if worker.is_err() {
            ui.ctx().request_repaint();
        }
    }
}

#[test]
fn remote_catalog_uses_only_verified_discovery_platforms() {
    use serde_json::json;
    let info = json!({"OSType": "linux", "Architecture": "amd64"});
    assert_eq!(remote_platform(&info).as_deref(), Some(&("linux".into(), "amd64".into())));
    for arch in [json!(""), json!("unknown"), json!(null)] {
        assert!(remote_platform(&json!({"OSType":"linux", "Architecture":arch})).is_none());
    }
}
