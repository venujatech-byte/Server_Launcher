use std::process::{Command, Output};

const CLEARED_DOCKER_ENV: [&str; 5] = [
    "DOCKER_HOST",
    "DOCKER_CONTEXT",
    "DOCKER_TLS_VERIFY",
    "DOCKER_CERT_PATH",
    "DOCKER_CONFIG",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngineTarget {
    context: String,
}

impl EngineTarget {
    pub fn new(context: impl Into<String>) -> Result<Self, &'static str> {
        let context = context.into();
        if context.trim().is_empty() {
            return Err("Docker context cannot be empty");
        }
        Ok(Self { context })
    }

    pub fn context(&self) -> &str {
        &self.context
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DockerCommand {
    args: Vec<String>,
}

impl DockerCommand {
    pub fn new(target: &EngineTarget, operation: impl Into<String>) -> Self {
        Self {
            args: vec!["--context".into(), target.context.clone(), operation.into()],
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
        let mut command = Command::new("docker");
        command.args(&self.args);
        for name in CLEARED_DOCKER_ENV {
            command.env_remove(name);
        }
        command
    }

    pub fn to_posix_shell(&self) -> String {
        std::iter::once("docker")
            .chain(self.args.iter().map(String::as_str))
            .map(quote_posix)
            .collect::<Vec<_>>()
            .join(" ")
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

fn run_probe(command: &mut Command) -> Result<Vec<u8>, ProbeFailure> {
    let output = command.output().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ProbeFailure::CliMissing
        } else {
            classify_probe_failure(&error.to_string())
        }
    })?;
    if !output.status.success() {
        return Err(classify_probe_failure(&output_text(&output)));
    }
    Ok(bound_output(&output.stdout, 1024 * 1024))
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

pub fn discover_local_engine() -> LocalEngineDiscovery {
    let mut context_command = Command::new("docker");
    context_command.arg("context").arg("show");
    for name in CLEARED_DOCKER_ENV {
        context_command.env_remove(name);
    }
    let context = match run_probe(&mut context_command) {
        Ok(output) => String::from_utf8_lossy(&output).trim().to_owned(),
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    };
    let target = match EngineTarget::new(context) {
        Ok(target) => target,
        Err(error) => {
            return LocalEngineDiscovery::Unavailable(ProbeFailure::CommandFailed(error.into()))
        }
    };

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
    match run_probe(&mut inspect) {
        Ok(output) if is_local_engine_endpoint(String::from_utf8_lossy(&output).trim()) => {}
        Ok(_) => return LocalEngineDiscovery::Unavailable(ProbeFailure::CommandFailed(
            "The active Docker context does not point to a local socket. Select a local Docker context.".into(),
        )),
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    }

    let version = match run_probe(
        &mut DockerCommand::new(&target, "version")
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
        &mut DockerCommand::new(&target, "info")
            .arg("--format")
            .arg("{{json .}}")
            .to_command(),
    )
    .and_then(|bytes| parse_json_output(&bytes))
    {
        Ok(value) => value,
        Err(failure) => return LocalEngineDiscovery::Unavailable(failure),
    };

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
    run_probe(&mut command.to_command())
        .ok()
        .map(|output| String::from_utf8_lossy(&output).trim().to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
