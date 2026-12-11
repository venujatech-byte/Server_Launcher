//! Apply Docker capture limits, private diagnostics and platform console policy.

use crate::{
    config::SshRemoteHost,
    launcher_logs::{Run, Source},
    remote::docker_capture,
};
use std::{
    io,
    process::{Command, Output},
    sync::atomic::AtomicBool,
    time::Duration,
};

pub(in crate::docker) fn ssh_output(
    host: &SshRemoteHost,
    command: Command,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
    partial: &mut (Vec<u8>, Vec<u8>),
) -> io::Result<Output> {
    let run = Run::remote(&command, Source::System, &host.id, Some(&host.name));
    run.redact_secret(&host.password);
    docker_capture(
        command,
        timeout,
        cancel,
        None,
        Some(partial),
        4 * 1024 * 1024,
        Some(run),
    )
}

pub(in crate::docker) fn output(
    command: Command,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
    input: Option<&[u8]>,
) -> io::Result<Output> {
    #[cfg(windows)]
    let command = {
        let mut command = command;
        crate::commands::hide_console(&mut command);
        command
    };
    docker_capture(command, timeout, cancel, input, None, 1024 * 1024, None)
}
