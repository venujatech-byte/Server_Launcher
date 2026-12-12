//! Run queued Docker work and record its final state.

use super::*;

fn diagnostic(message: String) -> String {
    let message = zeroize::Zeroizing::new(message);
    redact(message.as_bytes(), &[])
}

impl Pending {
    pub(super) fn run(self) {
        {
            let mut data = self.job.data.lock().unwrap();
            if data.state == JobState::Canceled {
                return;
            }
            self.job.change_state(&mut data, JobState::Running);
            data.started_at = Some(SystemTime::now());
        }
        self.job.mirror_build(&format!(
            "Building on {}",
            self.job.snapshot().target.label()
        ));
        self.job.live.lock().unwrap().stage = "Checking prerequisites";
        self.job.persist_history();
        self.job.wake();
        let check = self.preflight.map_or(Ok(()), |check| check());
        if check.is_err() || self.job.cancel_requested() {
            let mut data = self.job.data.lock().unwrap();
            data.finished_at = Some(SystemTime::now());
            if self.job.cancel_requested() {
                self.job.change_state(&mut data, JobState::Canceled);
            } else if let Err(error) = check {
                self.job.change_state(&mut data, JobState::Failed);
                data.output = diagnostic(error).into();
            }
            let state = data.state;
            drop(data);
            self.job.mirror_build(crate::docker::builds::state(state));
            self.job.persist_history();
            self.job.wake();
            return;
        }
        self.job.live.lock().unwrap().stage = "Starting engine command";
        let recorded_in_runner = matches!(&self.task, Task::Command(_) | Task::Create(_) | Task::Archive(_));
        let mut output_policy = self.output;
        let result = match self.task {
            Task::Login(command, secret, access) => {
                crate::docker::registry::login_process(command, &access, secret, &self.job, self.timeout)
            }
            Task::Archive(archive) => archive.run(
                &self.job, self.timeout, std::mem::replace(&mut output_policy, JobOutput::Hidden),
            ),
            Task::Build(request) => request.run(&self.job, self.timeout),
            Task::Create(request) => request.run(&self.job, self.timeout),
            Task::Command(command) => {
                let output = std::mem::replace(&mut output_policy, JobOutput::Hidden);
                capture_job(command, self.timeout, &self.job, output, None, None)
            }
        };
        let dispatched = self.job.live.lock().unwrap().dispatched;
        let mut data = self.job.data.lock().unwrap();
        data.finished_at = Some(SystemTime::now());
        let (state, output) = match result {
            Ok(output) => {
                let state = if output.status.success() {
                    JobState::Succeeded
                } else if output.status.code().is_none()
                    || (self.remote && output.status.code() == Some(255))
                {
                    JobState::Unknown
                } else {
                    JobState::Failed
                };
                let mut bytes = output.stdout;
                bytes.extend_from_slice(b"\n");
                bytes.extend_from_slice(&output.stderr);
                (
                    state,
                    if recorded_in_runner {
                        String::from_utf8_lossy(&bytes).trim().to_owned()
                    } else {
                        output_policy.render(&bytes)
                    },
                )
            }
            Err(_) if !dispatched && self.job.cancel_requested() => {
                (JobState::Canceled, String::new())
            }
            Err(error)
                if !dispatched
                    && matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                    ) =>
            {
                (
                    JobState::Failed,
                    "Could not launch the Docker command.".into(),
                )
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::AlreadyExists | io::ErrorKind::InvalidInput
                ) =>
            {
                (JobState::Failed, diagnostic(error.to_string()))
            }
            Err(_) if !dispatched => (
                JobState::Failed,
                "Could not prepare or launch the Docker command.".into(),
            ),
            // A killed client or lost connection does not establish what the engine did.
            Err(error) => {
                let (_, live) = self.job.activity();
                let mut text = if error.kind() == io::ErrorKind::FileTooLarge {
                    "Client output exceeded the capture limit. Engine outcome could not be confirmed."
                } else {
                    "Engine outcome could not be confirmed."
                }
                .to_owned();
                if !live.trim().is_empty() {
                    text.push_str("\n\n");
                    text.push_str(&live);
                }
                text.truncate(text.floor_char_boundary(OUTPUT_LIMIT));
                (JobState::Unknown, text)
            }
        };
        self.job.change_state(&mut data, state);
        data.output = output.into();
        drop(data);
        self.job.mirror_build(crate::docker::builds::state(state));
        self.job.persist_history();
        self.job.wake();
    }
}

#[test]
fn job_diagnostics_keep_context_without_exposing_credentials() {
    let error = io::Error::new(io::ErrorKind::InvalidInput, "Buildx failed\nAuthorization: Bearer fixture");
    assert_eq!(diagnostic(error.to_string()), "Buildx failed\n[redacted]\n");
}
