//! Send registry credentials over protected input and queue authentication.

use crate::docker::{
    image_actions::valid_reference,
    jobs::{capture_job, Job, JobOutput, JobQueue},
    Engine,
};
use std::{
    borrow::Cow,
    io,
    process::{Command, Output},
    time::Duration,
};
use zeroize::Zeroizing;

#[derive(PartialEq, Eq)]
pub struct Destination<'a> {
    pub registry: &'a str,
    pub repository: Cow<'a, str>,
    pub tag: &'a str,
}

impl<'a> Destination<'a> {
    pub fn parse(input: &'a str) -> Option<Self> {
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
        let (registry, repository) = match name.split_once('/') {
            Some((first, rest)) if first.contains(['.', ':']) || first == "localhost" => {
                (first, rest)
            }
            _ => ("docker.io", name),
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
        let repository = if registry == "docker.io" && !repository.contains('/') {
            Cow::Owned(format!("library/{repository}"))
        } else {
            Cow::Borrowed(repository)
        };
        Some(Self { registry, repository, tag })
    }

    fn reference(&self) -> String {
        format!("{}/{}:{}", self.registry, self.repository, self.tag)
    }
}

pub fn push(
    engine: &Engine,
    queue: &mut JobQueue,
    id: &str,
    destination: &Destination<'_>,
) -> Result<Job, String> {
    crate::docker::images::validate_id(id)?;
    let target = engine.clone();
    let expected = id.to_owned();
    let reference = destination.reference();
    let reviewed = reference.clone();
    queue
        .submit_checked(
            engine.job_engine(),
            "image",
            &["push", "--", &reference],
            Duration::from_secs(900),
            JobOutput::Redact(Vec::new()),
            Some(Box::new(move |cancel| {
                let info = target.inspect("image", &reviewed, cancel)?;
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
    destination: &Destination<'_>,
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
        destination.registry,
    ];
    queue
        .submit_login(engine.job_engine(), &args, secret)
        .map_err(|error| error.to_string())
}

fn valid_secret(secret: &str) -> bool {
    !secret.is_empty() && secret.len() <= 480 && !secret.contains(['\0', '\r', '\n'])
}

pub fn login_process(
    command: Command,
    access: &crate::docker::sudo::Access,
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
    if !valid_secret(&secret) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid registry credential.",
        ));
    }
    let input = access.secret_input(secret)?;
    capture_job(command, timeout, job, JobOutput::Hidden, Some(input), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations_keep_registry_ports_and_exact_tags() {
        let destination = Destination::parse("registry.example:5000/team/image:dev").unwrap();
        assert_eq!(destination.registry, "registry.example:5000");
        assert!(matches!(destination.repository, Cow::Borrowed("team/image")));
        assert_eq!(destination.tag, "dev");
        assert_eq!(
            Destination::parse("ubuntu").unwrap().reference(),
            "docker.io/library/ubuntu:latest"
        );
        assert!(Destination::parse("example.com/path@sha256:abcdef").is_none());
        assert!(!valid_secret("secret\nnext"));
    }
}
