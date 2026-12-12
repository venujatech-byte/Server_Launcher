//! Validate container creation settings and run secret-bearing create requests.

use crate::docker::{
    jobs::{capture_job, Job, JobOutput},
    DockerCommand, Engine,
};
use std::{
    io::{self, Seek, Write},
    net::IpAddr,
    process::{Output, Stdio},
    time::Duration,
};
use zeroize::Zeroizing;

pub(super) fn installed_images(
    engine: Engine,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<String>, String> {
    let format = r#"{{json (printf "%s:%s" .Repository .Tag)}}"#;
    let output = engine.read_with_cancel("image", &["ls", "--format", format], Some(cancel))?;
    tagged_images(&output)
}

fn tagged_images(output: &str) -> Result<Vec<String>, String> {
    let mut tags = Vec::new();
    for row in crate::docker::parsers::json_rows::<String>(output) {
        let tag = row.map_err(|_| "Docker returned an unreadable image reference.")?;
        if tag.ends_with(":<none>") || tag.starts_with("<none>:") {
            continue;
        }
        if !crate::docker::image_actions::valid_reference(&tag) {
            return Err("Docker returned an invalid image reference.".into());
        }
        tags.push(tag);
    }
    tags.sort_unstable();
    tags.dedup();
    Ok(tags)
}

#[derive(Default)]
pub(super) struct Port {
    pub(super) bind: String,
    pub(super) host: String,
    pub(super) container: String,
    pub(super) udp: bool,
}

impl Port {
    pub(super) fn new() -> Self {
        Self {
            bind: "127.0.0.1".into(),
            ..Self::default()
        }
    }

    pub(super) fn address(&self) -> Result<IpAddr, String> {
        self.bind
            .trim()
            .parse()
            .map_err(|_| "Enter a valid bind IP address.".into())
    }

    fn flag(&self) -> Result<String, String> {
        let ip = self.address()?;
        let port = |value: &str| {
            value
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| "Enter host and container ports from 1 to 65535.".to_owned())
        };
        let host = port(&self.host)?;
        let container = port(&self.container)?;
        let ip = match ip {
            IpAddr::V4(ip) => ip.to_string(),
            IpAddr::V6(ip) => format!("[{ip}]"),
        };
        let protocol = if self.udp { "udp" } else { "tcp" };
        Ok(format!("{ip}:{host}:{container}/{protocol}"))
    }
}

pub(super) struct Mount {
    pub(super) source: String,
    pub(super) destination: String,
    pub(super) read_only: bool,
}

impl Default for Mount {
    fn default() -> Self {
        Self {
            source: String::new(),
            destination: String::new(),
            read_only: true,
        }
    }
}

impl Mount {
    fn flag(&self, windows_local: bool) -> Result<String, String> {
        let source = self.source.trim();
        let destination = self.destination.trim();
        let clean = |value: &str| !value.contains([',', '"', '\n', '\r', '\0']);
        let drive_path = windows_local
            && source.as_bytes().get(0..3).is_some_and(|prefix| {
                prefix[0].is_ascii_alphabetic()
                    && prefix[1] == b':'
                    && matches!(prefix[2], b'/' | b'\\')
            });
        if !(drive_path || source.starts_with('/'))
            || !destination.starts_with('/')
            || !clean(source)
            || !clean(destination)
        {
            return Err("Bind mounts require absolute engine-host and container paths without commas or quotes.".into());
        }
        let mode = if self.read_only { ",readonly" } else { "" };
        Ok(format!("type=bind,src={source},dst={destination}{mode}"))
    }
}

#[derive(Default)]
pub struct Create {
    pub open: bool,
    pub(super) image: String,
    pub(super) image_label: Option<String>,
    pub(super) name: String,
    pub(super) ports: Vec<Port>,
    pub(super) mounts: Vec<Mount>,
    pub(super) environment: Zeroizing<String>,
    pub(super) cpus: String,
    pub(super) memory_mib: String,
    pub(super) restart: Restart,
    pub(super) error: Option<String>,
    pub(super) port_index: usize,
    pub(super) mount_index: usize,
    pub(super) image_request: Option<crate::docker::ui_kit::requests::Read<Vec<String>>>,
    pub(super) images: Option<Result<Vec<String>, String>>,
}

#[derive(Default, Copy, Clone, Eq, PartialEq)]
pub(super) enum Restart {
    #[default]
    No,
    OnFailure,
    Always,
    UnlessStopped,
}

impl Restart {
    pub(super) fn cli(self) -> &'static str {
        match self {
            Self::No => "no",
            Self::OnFailure => "on-failure",
            Self::Always => "always",
            Self::UnlessStopped => "unless-stopped",
        }
    }
}

pub(in crate::docker) struct EnvironmentCreate {
    pub(in crate::docker) engine: Engine,
    pub(in crate::docker) args: Vec<String>,
    pub(in crate::docker) environment: Zeroizing<String>,
}

impl EnvironmentCreate {
    pub(in crate::docker) fn run(self, job: &Job, timeout: Duration) -> io::Result<Output> {
        let Self { engine, mut args, environment } = self;
        let delimiter = args.iter().position(|arg| arg == "--").ok_or(io::ErrorKind::InvalidInput)?;
        let file;
        // Docker reads the env file on the CLI host. A Linux CLI can read stdin directly.
        let (path, input) = if cfg!(windows) && matches!(engine, Engine::Local(_)) {
            let mut temporary = tempfile::NamedTempFile::new()?;
            temporary.write_all(environment.as_bytes())?;
            file = temporary;
            let path = file.path().to_str().ok_or(io::ErrorKind::InvalidInput)?;
            (path, Stdio::null())
        } else {
            let mut temporary = tempfile::tempfile()?;
            temporary.write_all(environment.as_bytes())?;
            temporary.rewind()?;
            ("/dev/stdin", Stdio::from(temporary))
        };
        drop(environment);
        args.splice(delimiter..delimiter, ["--env-file".into(), path.into()]);
        let command = engine.command(DockerCommand::new(engine.target(), "container").args(args));
        capture_job(command, timeout, job, JobOutput::Hidden, input)
    }
}

impl Create {
    pub(in crate::docker) fn set_published_port(&mut self, published: u16, container: u16, exposed: bool) {
        self.ports = vec![Port {
            bind: if exposed { "0.0.0.0" } else { "127.0.0.1" }.into(),
            host: published.to_string(),
            container: container.to_string(),
            udp: false,
        }];
    }

    pub fn from_image(id: String, label: String) -> Self {
        Self {
            open: true,
            image: id,
            image_label: Some(label),
            ..Self::default()
        }
    }

    pub(super) fn flags(&self, windows_local: bool) -> Result<(Vec<String>, Zeroizing<String>), String> {
        let image = self.image.trim();
        let name = self.name.trim();
        if image.is_empty()
            || image.len() > 512
            || !image
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".-_/+:@".contains(&byte))
            || !image.as_bytes()[0].is_ascii_alphanumeric()
        {
            return Err("Enter an image reference such as nginx:latest.".into());
        }
        if name.is_empty()
            || name.len() > 255
            || !name.as_bytes()[0].is_ascii_alphanumeric()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
        {
            return Err(
                "Enter a container name using letters, digits, dots, underscores, or hyphens."
                    .into(),
            );
        }
        let mut args = vec![
            "create".into(),
            "--pull=never".into(),
            "--name".into(),
            name.into(),
            "--restart".into(),
            self.restart.cli().into(),
        ];
        for port in &self.ports {
            args.extend(["--publish".into(), port.flag()?]);
        }
        for mount in &self.mounts {
            args.extend(["--mount".into(), mount.flag(windows_local)?]);
        }
        let mut environment = Zeroizing::new(String::new());
        for line in self
            .environment
            .lines()
            .filter(|line| !line.trim().is_empty())
        {
            let Some((name, _)) = line.split_once('=') else {
                return Err("Enter environment variables as NAME=value, one per line.".into());
            };
            let mut name = name.bytes();
            if line.contains('\0')
                || !name
                    .next()
                    .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
                || !name.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            {
                return Err("An environment variable has an invalid name.".into());
            }
            environment.push_str(line);
            environment.push('\n');
        }
        if !self.cpus.trim().is_empty() {
            let raw = self.cpus.trim();
            if !raw
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
                || !raw
                    .parse::<f64>()
                    .is_ok_and(|value| value.is_finite() && value > 0.0)
            {
                return Err("Enter a positive CPU limit such as 0.5 or 2.".into());
            }
            args.extend(["--cpus".into(), raw.into()]);
        }
        if !self.memory_mib.trim().is_empty() {
            let memory = self
                .memory_mib
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|value| *value >= 6 && *value <= (i64::MAX as u64 >> 20))
                .ok_or_else(|| "Enter a memory limit of at least 6 MiB.".to_owned())?;
            args.extend(["--memory".into(), format!("{memory}m")]);
        }
        args.extend(["--".into(), image.into()]);
        Ok((args, environment))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_images_require_json_and_list_each_tag_once() {
        let rows = r#""z:v1"
"<none>:<none>"
"registry:5000/app:v2"
"z:v1""#;
        assert_eq!(tagged_images(rows).unwrap(), ["registry:5000/app:v2", "z:v1"]);
        assert!(tagged_images("").unwrap().is_empty());
        assert!(tagged_images("bad row").is_err());
        assert!(tagged_images(r#""--force""#).is_err());
    }

    #[test]
    fn selected_image_is_passed_by_digest() {
        let id = format!("sha256:{}", "a".repeat(64));
        let mut form = Create::from_image(id.clone(), "app:latest".into());
        form.name = "fixture".into();
        assert_eq!(form.flags(false).unwrap().0.last(), Some(&id));
    }

    #[test]
    fn create_defaults_to_loopback_and_read_only_mounts() {
        let mut create = Create {
            image: "nginx:latest".into(),
            name: "fixture".into(),
            ports: vec![Port {
                host: "8080".into(),
                container: "80".into(),
                ..Port::new()
            }],
            mounts: vec![Mount {
                source: "/tmp/fixture".into(),
                destination: "/data".into(),
                ..Mount::default()
            }],
            ..Create::default()
        };
        create.environment.push_str("APP_VALUE=fixture value\n");
        let (flags, environment) = create.flags(false).unwrap();
        assert_eq!(environment.as_str(), "APP_VALUE=fixture value\n");
        assert!(!flags.iter().any(|flag| flag.contains("fixture value")));
        assert!(flags.iter().any(|flag| flag == "127.0.0.1:8080:80/tcp"));
        assert!(flags
            .iter()
            .any(|flag| flag == "type=bind,src=/tmp/fixture,dst=/data,readonly"));
        assert!(flags.ends_with(&["--".into(), "nginx:latest".into()]));
        create.ports[0].host = "65536".into();
        assert!(create.flags(false).is_err());
    }
}
