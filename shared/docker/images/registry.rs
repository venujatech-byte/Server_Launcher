//! Send registry credentials over protected input and queue authentication.

use crate::docker::{
    image_actions::valid_reference,
    jobs::{Job, JobEngine, JobOutput, JobQueue},
    Engine,
};
use std::{
    io::{self, Write},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub struct Destination {
    pub reference: String,
    pub registry: String,
    pub repository: String,
    pub tag: String,
}

impl Destination {
    pub fn parse(input: &str) -> Option<Self> {
        if !valid_reference(input) || input.contains('@') {
            return None;
        }
        let last_slash = input.rfind('/');
        let colon = input
            .rfind(':')
            .filter(|colon| last_slash.is_none_or(|slash| *colon > slash));
        let (name, tag) = colon.map_or((input, "latest"), |index| {
            (&input[..index], &input[index + 1..])
        });
        if tag.is_empty()
            || tag.len() > 128
            || !tag
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
        {
            return None;
        }
        let (registry, mut repository) = match name.split_once('/') {
            Some((first, rest)) if first.contains(['.', ':']) || first == "localhost" => {
                (first, rest.to_owned())
            }
            _ => ("docker.io", name.to_owned()),
        };
        if !registry
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte))
        {
            return None;
        }
        if repository.split('/').any(|part| {
            part.is_empty()
                || !part.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
                })
        }) {
            return None;
        }
        if registry == "docker.io" && !repository.contains('/') {
            repository = format!("library/{repository}");
        }
        Some(Self {
            reference: format!("{registry}/{repository}:{tag}"),
            registry: registry.to_owned(),
            repository,
            tag: tag.to_owned(),
        })
    }
}

fn job_engine(engine: &Engine) -> JobEngine<'_> {
    match engine {
        Engine::Local(target) => JobEngine::Local(target),
        Engine::Remote(engine) => JobEngine::Ssh(engine),
    }
}

pub fn push(
    engine: &Engine,
    queue: &mut JobQueue,
    id: &str,
    destination: &Destination,
) -> Result<Job, String> {
    crate::docker::images::validate_id(id)?;
    let target = engine.clone();
    let expected = id.to_owned();
    let reference = destination.reference.clone();
    queue
        .submit_checked(
            job_engine(engine),
            "image",
            &["push", "--", &destination.reference],
            Duration::from_secs(900),
            JobOutput::Redact(Vec::new()),
            Some(Box::new(move || {
                let info = crate::docker::images::inspect_image(&target, &reference)?;
                if info["Id"].as_str() == Some(&expected) {
                    Ok(())
                } else {
                    Err(
                        "The tag now points to a different image. Refresh and review it again."
                            .into(),
                    )
                }
            })),
        )
        .map_err(|error| error.to_string())
}

pub fn login(
    engine: &Engine,
    queue: &mut JobQueue,
    destination: &Destination,
    username: &str,
    secret: Zeroizing<String>,
) -> Result<Job, String> {
    if username.is_empty()
        || username.len() > 255
        || username
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("Enter a valid registry username.".into());
    }
    if !valid_secret(&secret) {
        return Err("Enter a password or token of up to 480 bytes with no line breaks.".into());
    }
    let args = [
        "--username",
        username,
        "--password-stdin",
        "--",
        &destination.registry,
    ];
    queue
        .submit_login(job_engine(engine), &args, secret)
        .map_err(|error| error.to_string())
}

fn valid_secret(secret: &str) -> bool {
    !secret.is_empty() && secret.len() <= 480 && !secret.contains(['\0', '\r', '\n'])
}

pub fn login_process(
    mut command: Command,
    secret: Zeroizing<String>,
    job: &Job,
    timeout: Duration,
) -> io::Result<Output> {
    if job.cancel_requested() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Registry login canceled.",
        ));
    }
    let (reader, mut writer) = io::pipe()?;
    // Bounded below the POSIX minimum PIPE_BUF so writing before spawn cannot stall.
    if !valid_secret(&secret) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid registry credential.",
        ));
    }
    writer.write_all(secret.as_bytes())?;
    writer.write_all(b"\n")?;
    drop(writer);
    drop(secret);
    command
        .stdin(Stdio::from(reader))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);

    let mut child = job.spawn_engine(&mut command)?;
    drop(command);
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(Output {
                    status,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
            Ok(None) if !job.cancel_requested() && start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(100));
            }
            state => {
                crate::docker::stop_stream(&mut child);
                return Err(state.err().unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::TimedOut, "Registry login did not finish.")
                }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations_keep_registry_ports_and_exact_tags() {
        let destination = Destination::parse("registry.example:5000/team/image:dev").unwrap();
        assert_eq!(destination.registry, "registry.example:5000");
        assert_eq!(destination.repository, "team/image");
        assert_eq!(destination.tag, "dev");
        assert_eq!(
            Destination::parse("ubuntu").unwrap().reference,
            "docker.io/library/ubuntu:latest"
        );
        assert!(Destination::parse("example.com/path@sha256:abcdef").is_none());
        assert!(!valid_secret("secret\nnext"));
    }
}
