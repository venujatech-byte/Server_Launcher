//! Draws the create container dialog and prepares its command.

use crate::docker::{
    jobs::{capture_job, Job, JobOutput, JobQueue, JobState},
    DockerCommand, Engine,
};
use egui::{RichText, Ui};
use std::{
    io::{self, Seek, Write},
    net::IpAddr,
    process::{Output, Stdio},
    time::Duration,
};
use zeroize::Zeroizing;

#[derive(Default)]
struct Port {
    bind: String,
    host: String,
    container: String,
    udp: bool,
}

impl Port {
    fn new() -> Self {
        Self {
            bind: "127.0.0.1".into(),
            ..Self::default()
        }
    }

    fn address(&self) -> Result<IpAddr, String> {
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

struct Mount {
    source: String,
    destination: String,
    read_only: bool,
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
    image: String,
    image_label: Option<String>,
    name: String,
    ports: Vec<Port>,
    mounts: Vec<Mount>,
    environment: Zeroizing<String>,
    cpus: String,
    memory_mib: String,
    restart: Restart,
    error: Option<String>,
}

#[derive(Default, Copy, Clone, Eq, PartialEq)]
enum Restart {
    #[default]
    No,
    OnFailure,
    Always,
    UnlessStopped,
}

impl Restart {
    fn cli(self) -> &'static str {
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

    fn flags(&self, windows_local: bool) -> Result<(Vec<String>, Zeroizing<String>), String> {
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

    pub fn render(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        stale: bool,
    ) -> Option<Job> {
        if !self.open {
            return None;
        }
        let mut close = false;
        let mut submitted = None;
        crate::docker::page::dialog(ui.ctx(), "docker-create", "New Container")
            .default_width(450.0)
            .max_height(ui.ctx().screen_rect().height() * 0.85)
            .show(ui.ctx(), |ui| {
                crate::docker::page::dialog_style(ui);
                ui.label(RichText::new(engine_name).color(crate::docker::page::theme(ui).text_muted));
                ui.label("Creates a stopped container from an image already on this engine.");
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().screen_rect().height() * 0.60).max(140.0))
                    .show(ui, |ui| {
                        if let Some(label) = &self.image_label {
                            ui.label(format!("Selected image: {label}"));
                            ui.label(
                                RichText::new(&self.image)
                                    .monospace()
                                    .color(crate::docker::page::theme(ui).text_muted),
                            );
                        } else {
                            field(ui, "Image", "nginx:latest", &mut self.image);
                        }
                        field(ui, "Name", "my-container", &mut self.name);
                        ui.add_space(7.0);
                        ui.label(RichText::new("Published ports").strong());
                        let mut remove = None;
                        for (index, port) in self.ports.iter_mut().enumerate() {
                            ui.push_id(("port", index), |ui| {
                                field(ui, "Bind address", "127.0.0.1", &mut port.bind);
                                field(ui, "Host port", "8080", &mut port.host);
                                field(ui, "Container port", "80", &mut port.container);
                                ui.checkbox(&mut port.udp, "UDP");
                                if port.address().is_ok_and(|address| !address.is_loopback()) {
                                    ui.colored_label(
                                        crate::docker::page::theme(ui).warning,
                                        "Public · Published ports can bypass host firewall rules.",
                                    );
                                }
                                if ui.button("Remove port").clicked() {
                                    remove = Some(index);
                                }
                            });
                        }
                        if let Some(index) = remove {
                            self.ports.remove(index);
                        }
                        if ui.button("Add port").clicked() {
                            self.ports.push(Port::new());
                        }

                        ui.add_space(7.0);
                        ui.label(RichText::new("Bind mounts").strong());
                        let mut remove = None;
                        for (index, mount) in self.mounts.iter_mut().enumerate() {
                            ui.push_id(("mount", index), |ui| {
                                field(ui, "Engine-host path", "/srv/data", &mut mount.source);
                                field(ui, "Container path", "/data", &mut mount.destination);
                                ui.checkbox(&mut mount.read_only, "Read-only");
                                if ui.button("Remove mount").clicked() {
                                    remove = Some(index);
                                }
                            });
                        }
                        if let Some(index) = remove {
                            self.mounts.remove(index);
                        }
                        if ui.button("Add mount").clicked() {
                            self.mounts.push(Mount::default());
                        }

                        ui.add_space(7.0);
                        ui.label(RichText::new("Environment").strong());
                        let mut edit = egui::TextEdit::multiline(&mut *self.environment)
                            .hint_text("NAME=value")
                            .desired_rows(3)
                            .show(ui);
                        edit.state.clear_undoer();
                        edit.state.store(ui.ctx(), edit.response.id);
                        ui.label(
                            RichText::new(
                                "Engine users with inspect access can read these values.",
                            )
                            .color(crate::docker::page::theme(ui).text_muted),
                        );
                        field(ui, "CPU limit", "Optional", &mut self.cpus);
                        field(ui, "Memory limit (MiB)", "Optional", &mut self.memory_mib);
                        ui.horizontal(|ui| {
                            ui.label("Restart policy");
                            egui::ComboBox::from_id_salt("restart-policy")
                                .selected_text(self.restart.cli())
                                .show_ui(ui, |ui| {
                                    for policy in [
                                        Restart::No,
                                        Restart::OnFailure,
                                        Restart::Always,
                                        Restart::UnlessStopped,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.restart,
                                            policy,
                                            policy.cli(),
                                        );
                                    }
                                });
                        });
                    });
                if let Some(error) = &self.error {
                    ui.colored_label(crate::docker::page::theme(ui).danger, error);
                }
                if stale {
                    ui.colored_label(
                        crate::docker::page::theme(ui).warning,
                        "Wait for the engine connection before creating a container.",
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(!stale, crate::docker::page::focus_button(crate::docker::page::primary(ui, "Create container")))
                        .clicked()
                    {
                        let windows_local = cfg!(windows) && matches!(engine, Engine::Local(_));
                        match self.flags(windows_local).and_then(|(args, environment)| {
                            queue.submit_create(engine, args, environment).map_err(|error| error.to_string())
                        }) {
                            Ok(job) => {
                                submitted = Some(job);
                                close = true;
                            }
                            Err(error) => self.error = Some(error),
                        }
                    }
                });
            });
        if close {
            *self = Self::default();
        }
        submitted
    }
}

fn field(ui: &mut Ui, label: &str, hint: &str, value: &mut String) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(value).hint_text(hint));
    });
}

pub fn job_message(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "Container creation queued.",
        JobState::Running => "Creating container…",
        JobState::Succeeded => "Container created.",
        JobState::Failed => {
            "Container creation failed. Check the image and settings on this engine."
        }
        JobState::Canceled => "Container creation canceled.",
        JobState::Unknown => "Creation outcome unknown. Check the container list before retrying.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
