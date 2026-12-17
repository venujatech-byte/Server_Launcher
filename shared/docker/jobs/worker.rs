//! Run queued Docker work and record its final state.

use super::*;

fn diagnostic(message: String) -> String {
    let message = zeroize::Zeroizing::new(message);
    redact(message.as_bytes(), &[])
}

fn unknown_reason(kind: io::ErrorKind, build: bool) -> &'static str {
    match kind {
        io::ErrorKind::FileTooLarge => "Client output exceeded the capture limit. Engine outcome could not be confirmed.",
        io::ErrorKind::TimedOut if build => "The build exceeded the launcher’s time limit. The engine outcome could not be confirmed. Check Jobs and the build log before retrying.",
        io::ErrorKind::NotConnected if build => "Image verification unavailable. Reconnect and use Recheck engine state in Jobs. Verify the image ID before retrying.",
        _ => "Engine outcome could not be confirmed.",
    }
}

impl Pending {
    pub(super) fn run(self) {
        let build_target = {
            let mut data = self.job.data.lock().unwrap();
            if data.state == JobState::Canceled {
                return;
            }
            let data = Arc::make_mut(&mut data);
            self.job.change_state(data, JobState::Running);
            data.started_at = Some(SystemTime::now());
            self.job.build.as_ref().map(|_| data.target.label())
        };
        if let Some(target) = build_target {
            self.job.mirror_build(&format!("Building on {target}"));
        }
        self.job.live.lock().unwrap().stage = "Checking prerequisites";
        self.job.persist_history();
        self.job.wake();
        let failure = self.preflight.and_then(|check| check(self.job.cancel_flag()).err());
        let mut policy = None;
        let result = if failure.is_some() || self.job.cancel_requested() {
            Err(io::Error::from(io::ErrorKind::Interrupted))
        } else {
            self.job.live.lock().unwrap().stage = "Starting engine command";
            let job = &self.job;
            let timeout = self.timeout;
            match self.task {
                Task::Login(command, secret, access) => {
                    policy = Some(self.output);
                    crate::docker::registry::login_process(command, &access, secret, job, timeout)
                }
                Task::Build(request) => {
                    policy = Some(self.output);
                    request.run(job, timeout)
                }
                Task::Create(request) => request.run(job, timeout),
                Task::Archive(archive) => archive.run(job, timeout, self.output),
                Task::Command(command) => {
                    capture_job(command, timeout, job, self.output, None, None)
                }
            }
        };
        let dispatched = self.job.live.lock().unwrap().dispatched;
        let mut guard = self.job.data.lock().unwrap();
        let data = Arc::make_mut(&mut guard);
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
                let text = match policy {
                    Some(policy) => policy.render(&bytes),
                    None => String::from_utf8_lossy(&bytes).trim().to_owned(),
                };
                (state, text)
            }
            Err(_) if !dispatched && self.job.cancel_requested() => {
                (JobState::Canceled, String::new())
            }
            Err(_) if let Some(message) = failure => (JobState::Failed, diagnostic(message)),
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
                let mut text = unknown_reason(error.kind(), self.job.build.is_some()).to_owned();
                if !live.trim().is_empty() {
                    text.push_str("\n\n");
                    text.push_str(&live);
                }
                text.truncate(text.floor_char_boundary(OUTPUT_LIMIT));
                (JobState::Unknown, text)
            }
        };
        self.job.change_state(data, state);
        data.output = output.into();
        drop(guard);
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

#[test]
fn missing_build_verification_points_to_read_only_reconciliation() {
    let kind = io::ErrorKind::NotConnected;
    assert!(unknown_reason(kind, true).contains("Recheck engine state"));
    assert!(!unknown_reason(kind, false).contains("image"));
}


#[test]
fn only_build_timeouts_report_the_launcher_deadline() {
    assert!(unknown_reason(io::ErrorKind::TimedOut, true).contains("launcher’s time limit"));
    assert!(!unknown_reason(io::ErrorKind::Interrupted, true).contains("time limit"));
    assert!(!unknown_reason(io::ErrorKind::TimedOut, false).contains("time limit"));
}
