#[path = "docker/archives.rs"]
mod archives;
#[path = "docker/builds.rs"]
mod builds;
#[path = "docker/compose.rs"]
mod compose;
#[path = "docker/compose_actions.rs"]
mod compose_actions;
#[path = "docker/containers.rs"]
mod containers;
#[path = "docker/context_upload.rs"]
mod context_upload;
#[path = "docker/create.rs"]
mod create;
#[path = "docker/dockerize.rs"]
mod dockerize;
#[path = "docker/dockerize_templates.rs"]
mod dockerize_templates;
#[path = "docker/dockerize_files.rs"]
mod dockerize_files;
#[path = "docker/dockerize_remote_files.rs"]
mod dockerize_remote_files;
#[path = "docker/dockerize_review.rs"]
pub mod dockerize_review;
#[path = "docker/events.rs"]
mod events;
#[path = "docker/exec.rs"]
mod exec;
#[path = "docker/image_actions.rs"]
mod image_actions;
#[path = "docker/images.rs"]
mod images;
#[path = "docker/jobs.rs"]
pub mod jobs;
#[path = "docker/jobs_view.rs"]
mod jobs_view;
#[path = "docker/lifecycle.rs"]
mod lifecycle;
#[path = "docker/logs.rs"]
mod logs;
#[path = "docker/maintenance.rs"]
mod maintenance;
#[path = "docker/networks.rs"]
mod networks;
#[path = "docker/page.rs"]
pub mod page;
#[path = "docker/registry.rs"]
mod registry;
#[path = "docker/sudo.rs"]
pub(crate) mod sudo;
#[path = "docker/stats.rs"]
mod stats;
#[path = "docker/tunnel.rs"]
mod tunnel;
#[path = "docker/volumes.rs"]
mod volumes;

use crate::config::SshRemoteHost;
use std::process::{Command, Output};
use std::time::Duration;

const CLEARED_DOCKER_ENV: [&str; 5] = [
    "DOCKER_HOST",
    "DOCKER_CONTEXT",
    "DOCKER_TLS_VERIFY",
    "DOCKER_CERT_PATH",
    "DOCKER_CONFIG",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngineTarget {
    option: &'static str,
    context: String,
    access: sudo::Access,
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
    access: sudo::Access,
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

    fn shell_command(&self, interactive: bool) -> String {
        let args = self.args.iter().map(|arg| quote_posix(arg)).collect::<Vec<_>>().join(" ");
        format!("{}'docker' {}", self.access.shell_prefix(interactive), args)
    }
}

fn remote_context_command() -> String {
    format!(
        "unset {}; exec docker context inspect --format {}",
        CLEARED_DOCKER_ENV.join(" "),
        quote_posix("{{json .Endpoints.docker}}"),
    )
}

pub fn remote_docker_command(command: &DockerCommand) -> String {
    format!(
        "unset {}; exec {}",
        CLEARED_DOCKER_ENV.join(" "),
        command.to_posix_shell()
    )
}

pub fn parse_remote_docker_endpoint(output: &str) -> Result<EngineTarget, String> {
    let value: serde_json::Value = serde_json::from_str(output.trim())
        .map_err(|error| format!("Invalid Docker context endpoint: {error}"))?;
    let endpoint = value["Host"]
        .as_str()
        .filter(|endpoint| {
            endpoint
                .strip_prefix("unix:///")
                .is_some_and(|path| !path.is_empty() && !path.contains(['\n', '\r', '\0']))
        })
        .ok_or_else(|| "Remote Docker context must point to a local Unix socket".to_owned())?;
    EngineTarget::endpoint(endpoint).map_err(str::to_owned)
}

fn discover_remote_docker_target(
    run: impl FnOnce(&str) -> Result<String, SshDockerFailure>,
) -> Result<EngineTarget, SshDockerFailure> {
    let endpoint = run(&remote_context_command())?;
    parse_remote_docker_endpoint(&endpoint)
        .map_err(|message| SshDockerFailure::Docker(ProbeFailure::CommandFailed(message)))
}

#[derive(Debug, PartialEq, Eq)]
pub enum SshDockerFailure {
    Transport(String),
    Docker(ProbeFailure),
}

#[derive(Clone)]
pub struct SshEngine {
    host: SshRemoteHost,
    endpoint: EngineTarget,
    #[cfg(unix)]
    query_socket_dir: Option<std::sync::Arc<tempfile::TempDir>>,
}

impl SshEngine {
    pub fn discover(mut host: SshRemoteHost) -> Result<Self, SshDockerFailure> {
        host.remote_cwd.clear();
        // A short, private path scopes the authenticated master to this engine.
        #[cfg(unix)]
        let query_socket_dir = tempfile::Builder::new()
            .prefix("sl-docker-")
            .tempdir_in("/tmp")
            .ok()
            .map(std::sync::Arc::new);
        #[cfg(unix)]
        let socket = query_socket_dir.as_deref().map(|dir| dir.path().join("ssh"));
        #[cfg(not(unix))]
        let socket: Option<std::path::PathBuf> = None;
        let endpoint = discover_remote_docker_target(|request| {
            docker_probe(ssh_query_command(&host, request, socket.as_deref()), &host)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        })?;
        Ok(Self {
            host,
            endpoint,
            #[cfg(unix)]
            query_socket_dir,
        })
    }

    pub fn probe(&self, operation: &str, args: &[&str]) -> Result<Vec<u8>, SshDockerFailure> {
        let command = DockerCommand::new(&self.endpoint, operation).args(args.iter().copied());
        docker_probe(remote_query_command(self, &remote_docker_command(&command)), &self.host)
    }
}

fn ssh_query_command(
    host: &SshRemoteHost,
    request: &str,
    socket: Option<&std::path::Path>,
) -> Command {
    #[cfg(unix)]
    if let Some(socket) = socket {
        return crate::remote::build_docker_cached_ssh_command(host, request, socket);
    }
    #[cfg(not(unix))]
    let _ = socket;
    crate::remote::build_docker_binary_ssh_command(host, request)
}

#[derive(Clone)]
enum Engine {
    Local(EngineTarget),
    Remote(SshEngine),
}

impl Engine {
    fn target(&self) -> &EngineTarget {
        match self {
            Self::Local(target) => target,
            Self::Remote(engine) => &engine.endpoint,
        }
    }

    fn read(&self, operation: &str, args: &[&str]) -> Result<String, String> {
        let result = match self {
            Self::Local(target) => run_probe(
                DockerCommand::new(target, operation)
                    .args(args.iter().copied())
                    .to_command(),
            )
            .map_err(SshDockerFailure::Docker),
            Self::Remote(engine) => engine.probe(operation, args),
        };
        result
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .map_err(|failure| match failure {
                SshDockerFailure::Transport(reason) => format!("SSH unavailable: {reason}"),
                SshDockerFailure::Docker(ProbeFailure::PermissionDenied(_)) => {
                    "Permission denied accessing the Docker socket.".into()
                }
                SshDockerFailure::Docker(ProbeFailure::CliMissing) => "Docker CLI missing.".into(),
                SshDockerFailure::Docker(
                    ProbeFailure::DaemonUnavailable(reason) | ProbeFailure::CommandFailed(reason),
                ) => reason,
            })
    }

    fn command(&self, docker: DockerCommand) -> Command {
        match self {
            Self::Local(_) => {
                let command = docker.to_command();
                #[cfg(windows)]
                let command = {
                    let mut command = command;
                    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
                    command
                };
                command
            }
            Self::Remote(engine) => remote_binary_command(engine, &remote_docker_command(&docker)),
        }
    }
}

fn remote_binary_command(engine: &SshEngine, script: &str) -> Command {
    sudo::ssh_command(script, &engine.endpoint.access, |request| {
        crate::remote::build_docker_binary_ssh_command(&engine.host, request)
    })
}

fn remote_query_command(engine: &SshEngine, script: &str) -> Command {
    #[cfg(unix)]
    let socket = engine.query_socket_dir.as_deref().map(|dir| dir.path().join("ssh"));
    #[cfg(not(unix))]
    let socket: Option<std::path::PathBuf> = None;
    sudo::ssh_command(script, &engine.endpoint.access, |request| {
        ssh_query_command(&engine.host, request, socket.as_deref())
    })
}

fn valid_container_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn stop_stream(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        // Let sudo relay termination to the elevated Docker process before killing the group.
        let group = -(child.id() as i32);
        if libc::kill(group, libc::SIGTERM) == 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        // The unreaped child still owns this process group, including any sshpass child.
        libc::kill(group, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn docker_probe(command: Command, host: &SshRemoteHost) -> Result<Vec<u8>, SshDockerFailure> {
    let uses_sshpass = command.get_program() == "sshpass" || command.get_args().nth(1).is_some_and(|arg| arg == "sshpass");
    let output = crate::remote::ssh_probe_output(Some(host), command, Duration::from_secs(15))
        .map_err(|error| SshDockerFailure::Transport(error.to_string()))?;
    match output.status.code() {
        Some(0) => Ok(output.stdout),
        Some(255) | None => Err(SshDockerFailure::Transport(output_text(&output))),
        Some(1..=7)
            if uses_sshpass && String::from_utf8_lossy(&output.stderr).contains("sshpass:") =>
        {
            Err(SshDockerFailure::Transport(output_text(&output)))
        }
        Some(127) => Err(SshDockerFailure::Docker(ProbeFailure::CliMissing)),
        _ => Err(SshDockerFailure::Docker(classify_probe_failure(
            &output_text(&output),
        ))),
    }
}

pub fn quote_posix(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn bound_output(bytes: &[u8], max_bytes: usize) -> Vec<u8> {
    bytes[..bytes.len().min(max_bytes)].to_vec()
}

pub fn parse_json_lines(input: &str) -> Result<Vec<serde_json::Value>, String> {
    input
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(|error| error.to_string()))
        .collect()
}

pub fn parse_inspect(input: &str) -> Result<Vec<serde_json::Value>, String> {
    let value: serde_json::Value =
        serde_json::from_str(input).map_err(|error| error.to_string())?;
    match value {
        serde_json::Value::Array(items) => Ok(items),
        item @ serde_json::Value::Object(_) => Ok(vec![item]),
        _ => Err("Docker inspect must return an object or array".into()),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormattedValue<T> {
    pub raw: String,
    pub value: Option<T>,
}

pub fn parse_formatted_bytes(raw: impl Into<String>) -> FormattedValue<u64> {
    let raw = raw.into();
    FormattedValue {
        value: parse_bytes_value(&raw),
        raw,
    }
}

fn parse_bytes_value(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    let split = raw.find(|ch: char| !ch.is_ascii_digit() && ch != '.')?;
    let (number, unit) = raw.split_at(split);
    if number.is_empty() || number.matches('.').count() > 1 {
        return None;
    }
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let (base, power) = match unit.trim().to_ascii_lowercase().as_str() {
        "b" | "byte" | "bytes" => (1_u128, 0_u32),
        "kb" => (1000, 1),
        "mb" => (1000, 2),
        "gb" => (1000, 3),
        "tb" => (1000, 4),
        "pb" => (1000, 5),
        "kib" => (1024, 1),
        "mib" => (1024, 2),
        "gib" => (1024, 3),
        "tib" => (1024, 4),
        "pib" => (1024, 5),
        _ => return None,
    };
    let multiplier = base.checked_pow(power)?;
    let whole = whole.parse::<u128>().ok()?.checked_mul(multiplier)?;
    let fraction = if fraction.is_empty() {
        0
    } else {
        let denominator = 10_u128.checked_pow(fraction.len().try_into().ok()?)?;
        fraction
            .parse::<u128>()
            .ok()?
            .checked_mul(multiplier)?
            .checked_div(denominator)?
    };
    u64::try_from(whole.checked_add(fraction)?).ok()
}

pub fn parse_formatted_percent(raw: impl Into<String>) -> FormattedValue<f64> {
    let raw = raw.into();
    let value = raw
        .trim()
        .strip_suffix('%')
        .and_then(|number| number.trim().parse::<f64>().ok())
        .filter(|number| number.is_finite() && *number >= 0.0);
    FormattedValue { raw, value }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProbeFailure {
    CliMissing,
    PermissionDenied(String),
    DaemonUnavailable(String),
    CommandFailed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct EngineCapabilities {
    pub target: EngineTarget,
    pub context_name: String,
    pub docker_version: String,
    pub api_version: Option<String>,
    pub os: String,
    pub architecture: String,
    pub rootless: Option<bool>,
    pub buildx_version: Option<String>,
    pub compose_version: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LocalEngineDiscovery {
    Online(EngineCapabilities),
    Unavailable(ProbeFailure),
    Blocked(String),
}

pub fn classify_probe_failure(message: &str) -> ProbeFailure {
    let lower = message.to_ascii_lowercase();
    if lower.contains("permission denied") || lower.contains("access is denied") {
        ProbeFailure::PermissionDenied(message.into())
    } else if lower.contains("cannot connect")
        || lower.contains("connection refused")
        || lower.contains("is the docker daemon running")
        || lower.contains("error during connect")
    {
        ProbeFailure::DaemonUnavailable(message.into())
    } else {
        ProbeFailure::CommandFailed(message.into())
    }
}

fn output_text(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.trim().is_empty() {
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    } else {
        stderr.trim().to_owned()
    }
}

fn run_probe(command: Command) -> Result<Vec<u8>, ProbeFailure> {
    let output = crate::remote::docker_process_output(command, Duration::from_secs(15), None, None)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ProbeFailure::CliMissing
            } else {
                classify_probe_failure(&error.to_string())
            }
        })?;
    if !output.status.success() {
        return Err(classify_probe_failure(&output_text(&output)));
    }
    Ok(output.stdout)
}

fn parse_json_output(bytes: &[u8]) -> Result<serde_json::Value, ProbeFailure> {
    serde_json::from_slice(bytes)
        .map_err(|error| ProbeFailure::CommandFailed(format!("Invalid Docker JSON: {error}")))
}

fn is_local_engine_endpoint(endpoint: &str) -> bool {
    let prefix = if cfg!(windows) {
        "npipe:////./pipe/"
    } else {
        "unix:///"
    };
    endpoint
        .strip_prefix(prefix)
        .is_some_and(|path| !path.is_empty())
}

fn windows_desktop_contexts(input: &str) -> Result<Vec<String>, String> {
    parse_json_lines(input).map(|rows| {
        rows.iter()
            .filter_map(|row| {
                let name = row["Name"].as_str()?;
                let endpoint = row["DockerEndpoint"].as_str()?;
                let allowed = match name {
                    "default" => endpoint.eq_ignore_ascii_case("npipe:////./pipe/docker_engine"),
                    "desktop-linux" => {
                        endpoint.eq_ignore_ascii_case("npipe:////./pipe/dockerDesktopLinuxEngine")
                    }
                    "desktop-windows" => {
                        endpoint.eq_ignore_ascii_case("npipe:////./pipe/dockerDesktopWindowsEngine")
                    }
                    _ => false,
                };
                allowed.then(|| name.to_owned())
            })
            .collect()
    })
}

fn engine_block_reason(os_type: &str) -> Option<&'static str> {
    match os_type {
        "linux" => None,
        "windows" => Some("Docker is using Windows containers. In the Docker Desktop tray menu, choose Switch to Linux containers, then refresh. Windows containers require Windows 10 or 11 Pro or Enterprise."),
        _ => Some("The engine did not report a supported Linux container mode."),
    }
}

#[cfg(windows)]
fn is_windows_server() -> bool {
    let mut command = Command::new("reg.exe");
    command.args([
        "query",
        r"HKLM\SYSTEM\CurrentControlSet\Control\ProductOptions",
        "/v",
        "ProductType",
    ]);
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    run_probe(command).is_ok_and(|output| {
        String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| line.split_whitespace().last())
            .any(|value| matches!(value, "ServerNT" | "LanmanNT"))
    })
}

fn discover_local_engine(access: sudo::Access) -> LocalEngineDiscovery {
    #[cfg(windows)]
    if is_windows_server() {
        return LocalEngineDiscovery::Blocked(
            "Docker Desktop is unsupported on Windows Server. Select a saved Linux SSH host."
                .into(),
        );
    }

    let mut context_command = Command::new("docker");
    context_command.arg("context").arg("show");
    for name in CLEARED_DOCKER_ENV {
        context_command.env_remove(name);
    }
    let context = match run_probe(context_command) {
        Ok(output) => String::from_utf8_lossy(&output).trim().to_owned(),
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    };
    let target = match EngineTarget::new(context) {
        Ok(target) => target,
        Err(error) => {
            return LocalEngineDiscovery::Unavailable(ProbeFailure::CommandFailed(error.into()))
        }
    };

    if cfg!(windows) {
        let mut list = Command::new("docker");
        list.args(["context", "ls", "--format", "{{json .}}"]);
        for name in CLEARED_DOCKER_ENV {
            list.env_remove(name);
        }
        let contexts = run_probe(list).and_then(|output| {
            windows_desktop_contexts(&String::from_utf8_lossy(&output))
                .map_err(ProbeFailure::CommandFailed)
        });
        match contexts {
            Ok(contexts) if contexts.contains(&target.context) => {}
            Ok(_) => return LocalEngineDiscovery::Blocked(
                "The active context does not point to a supported Docker Desktop engine. Select a local Docker Desktop context, then refresh.".into(),
            ),
            Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
        }
    }

    let mut inspect = Command::new("docker");
    inspect.args([
        "context",
        "inspect",
        "--format",
        "{{.Endpoints.docker.Host}}",
        "--",
        &target.context,
    ]);
    for name in CLEARED_DOCKER_ENV {
        inspect.env_remove(name);
    }
    let endpoint = match run_probe(inspect) {
        Ok(output) => String::from_utf8_lossy(&output).trim().to_owned(),
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    };
    if !is_local_engine_endpoint(&endpoint) {
        return LocalEngineDiscovery::Blocked(
            "The active Docker context does not point to a local socket. Select a local Docker context.".into(),
        );
    }
    let context_name = target.context;
    let target = EngineTarget {
        option: "--host",
        context: endpoint,
        access,
    };

    let version = match run_probe(
        DockerCommand::new(&target, "version")
            .arg("--format")
            .arg("{{json .}}")
            .to_command(),
    )
    .and_then(|bytes| parse_json_output(&bytes))
    {
        Ok(value) => value,
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    };
    let info = match run_probe(
        DockerCommand::new(&target, "info")
            .arg("--format")
            .arg("{{json .}}")
            .to_command(),
    )
    .and_then(|bytes| parse_json_output(&bytes))
    {
        Ok(value) => value,
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    };

    if let Some(reason) = engine_block_reason(info["OSType"].as_str().unwrap_or_default()) {
        return LocalEngineDiscovery::Blocked(reason.into());
    }

    let server = &version["Server"];
    let docker_version = server["Version"]
        .as_str()
        .or_else(|| version["Client"]["Version"].as_str())
        .unwrap_or("unknown")
        .to_owned();
    let security_options = info["SecurityOptions"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let buildx_version = plugin_version(&target, &["buildx", "version"]);
    let compose_version = plugin_version(&target, &["compose", "version"]);
    LocalEngineDiscovery::Online(EngineCapabilities {
        target,
        context_name,
        docker_version,
        api_version: server["ApiVersion"].as_str().map(str::to_owned),
        os: info["OSType"].as_str().unwrap_or("unknown").to_owned(),
        architecture: info["Architecture"]
            .as_str()
            .unwrap_or("unknown")
            .to_owned(),
        rootless: info["SecurityOptions"].as_array().map(|_| {
            security_options
                .iter()
                .any(|value| value.contains("rootless"))
        }),
        buildx_version,
        compose_version,
    })
}

fn plugin_version(target: &EngineTarget, args: &[&str]) -> Option<String> {
    let mut command = DockerCommand::new(target, args[0]);
    command = command.args(args[1..].iter().copied());
    run_probe(command.to_command())
        .ok()
        .map(|output| String::from_utf8_lossy(&output).trim().to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_contexts_accept_only_recognized_local_pipes() {
        let rows = r#"{"Name":"desktop-linux","DockerEndpoint":"npipe:////./pipe/dockerDesktopLinuxEngine"}
{"Name":"default","DockerEndpoint":"tcp://example.com:2375"}
{"Name":"desktop-windows","DockerEndpoint":"npipe:////./pipe/dockerDesktopWindowsEngine"}"#;
        assert_eq!(
            windows_desktop_contexts(rows).unwrap(),
            ["desktop-linux", "desktop-windows"]
        );
        assert!(engine_block_reason("linux").is_none());
        assert!(engine_block_reason("windows")
            .unwrap()
            .contains("Switch to Linux containers"));
        assert!(engine_block_reason("").is_some());
    }

    #[test]
    fn command_uses_explicit_context_and_quotes_each_argument() {
        let target = EngineTarget::new("dev box").unwrap();
        let command = DockerCommand::new(&target, "run")
            .arg("--name")
            .arg("it's fine");
        assert_eq!(
            command.argv(),
            ["--context", "dev box", "run", "--name", "it's fine"]
        );
        assert_eq!(
            command.to_posix_shell(),
            "'docker' '--context' 'dev box' 'run' '--name' 'it'\\''s fine'"
        );
    }

    #[test]
    fn command_clears_ambient_target_overrides() {
        let target = EngineTarget::new("desktop-linux").unwrap();
        let command = DockerCommand::new(&target, "info").to_command();
        for name in CLEARED_DOCKER_ENV {
            assert!(command
                .get_envs()
                .any(|(key, value)| { key == name && value.is_none() }));
        }
    }

    #[test]
    fn output_is_bounded() {
        assert_eq!(bound_output(b"abcdef", 3), b"abc");
        assert_eq!(bound_output(b"abc", 8), b"abc");
    }

    #[test]
    fn parses_json_lines_and_inspect_shapes() {
        assert_eq!(
            parse_json_lines("{\"a\":1}\n\n{\"b\":2}\n").unwrap().len(),
            2
        );
        assert_eq!(parse_inspect("{\"Id\":\"abc\"}").unwrap().len(), 1);
        assert_eq!(parse_inspect("[]").unwrap().len(), 0);
        assert!(parse_json_lines("not json").is_err());
        assert!(parse_inspect("null").is_err());
    }

    #[test]
    fn parses_formatted_bytes_without_losing_raw_value() {
        assert_eq!(
            parse_formatted_bytes("1.5kB"),
            FormattedValue {
                raw: "1.5kB".into(),
                value: Some(1500)
            }
        );
        assert_eq!(parse_formatted_bytes("2.352MiB").value, Some(2_466_250));
        assert_eq!(parse_formatted_bytes("539kB / 606kB").value, None);
        assert_eq!(parse_formatted_bytes("unknown").value, None);
    }

    #[test]
    fn parses_percent_values_defensively() {
        assert_eq!(
            parse_formatted_percent("0.03%"),
            FormattedValue {
                raw: "0.03%".into(),
                value: Some(0.03)
            }
        );
        assert_eq!(parse_formatted_percent("not available").value, None);
        assert_eq!(parse_formatted_percent("NaN%").value, None);
    }

    #[test]
    fn classifies_probe_failures_without_hiding_permissions() {
        assert_eq!(
            classify_probe_failure("permission denied while connecting to docker.sock"),
            ProbeFailure::PermissionDenied(
                "permission denied while connecting to docker.sock".into()
            )
        );
        assert!(matches!(
            classify_probe_failure("Cannot connect to the Docker daemon"),
            ProbeFailure::DaemonUnavailable(_)
        ));
        assert!(matches!(
            classify_probe_failure("unsupported command"),
            ProbeFailure::CommandFailed(_)
        ));
    }

    #[test]
    fn docker_transport_reuses_saved_ssh_target_and_host_key_policy() {
        let mut host = crate::remote::parse_ssh_config_str(
            "Host docker\n HostName 192.0.2.4\n User deploy\n Port 2222\n IdentityFile ~/.ssh/docker_key\n",
            std::path::Path::new("/home/testuser"),
        )
        .remove(0);
        host.strict_host_key = true;
        let command = crate::remote::build_docker_binary_ssh_command(&host, &remote_context_command());
        let args = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(args.windows(2).any(|pair| pair == ["-p", "2222"]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["-i", "/home/testuser/.ssh/docker_key"]));
        assert!(args.iter().any(|arg| arg == "-T"));
        assert!(args.iter().any(|arg| arg == "StrictHostKeyChecking=yes"));
        assert!(args.iter().any(|arg| arg == "deploy@192.0.2.4"));
        assert!(args
            .last()
            .unwrap()
            .contains("unset DOCKER_HOST DOCKER_CONTEXT"));
    }

    #[cfg(unix)]
    #[test]
    fn shared_ssh_queries_keep_host_policy_and_use_the_private_socket() {
        let mut host = crate::remote::parse_ssh_config_str(
            "Host docker\n HostName 192.0.2.4\n User deploy\n Port 2222\n",
            std::path::Path::new("/home/testuser"),
        )
        .remove(0);
        host.strict_host_key = true;
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("ssh");
        let request = remote_context_command();
        let command = ssh_query_command(&host, &request, Some(&socket));
        let args = command.get_args().collect::<Vec<_>>();
        let target = args.iter().position(|&arg| arg == "deploy@192.0.2.4").unwrap();
        assert!(args[..target].contains(&std::ffi::OsStr::new("ControlMaster=auto")));
        assert!(args[..target].contains(&std::ffi::OsStr::new("StrictHostKeyChecking=yes")));
        assert!(args[..target].windows(2).any(|pair| pair == ["-S".as_ref(), socket.as_os_str()]));
        assert_eq!(args[target + 1], request.as_str());
    }

    #[test]
    fn remote_discovery_preserves_transport_errors() {
        let failure = discover_remote_docker_target(|_| {
            Err(SshDockerFailure::Transport("host key changed".into()))
        });
        assert_eq!(
            failure,
            Err(SshDockerFailure::Transport("host key changed".into()))
        );
    }

    #[test]
    fn resolves_ssh_target_with_a_fake_remote_runner() {
        let mut requests = Vec::new();
        let target = discover_remote_docker_target(|request| {
            requests.push(request.to_owned());
            assert!(request.contains("docker context inspect --format"));
            Ok(r#"{"Host":"unix:///run/user/1000/docker.sock"}"#.into())
        })
        .unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(target.context(), "unix:///run/user/1000/docker.sock");
        assert_eq!(
            DockerCommand::new(&target, "info").argv()[..2],
            ["--host", "unix:///run/user/1000/docker.sock"]
        );
    }

    #[test]
    fn rejects_remote_contexts_that_point_at_other_engines() {
        assert!(parse_remote_docker_endpoint(r#"{"Host":"ssh://other-host"}"#).is_err());
        assert!(parse_remote_docker_endpoint(r#"{"Host":"tcp://example:2376"}"#).is_err());
    }

    #[test]
    fn remote_commands_clear_docker_overrides_before_running() {
        let target = EngineTarget::new("selected").unwrap();
        let command = DockerCommand::new(&target, "info");
        let shell = remote_docker_command(&command);
        assert!(shell.starts_with("unset DOCKER_HOST DOCKER_CONTEXT DOCKER_TLS_VERIFY DOCKER_CERT_PATH DOCKER_CONFIG; exec "));
        assert!(shell.contains("'--context' 'selected'"));
    }
}
