//! Prepare Docker job commands, input, deadlines and preflight checks.

use super::*;

pub(in crate::docker) fn unused_name(
    engine: crate::docker::Engine, kind: &'static str, name: &str, conflict: &'static str,
) -> Preflight {
    let expected = name.to_owned();
    Box::new(move |cancel| {
        let filter = format!("name={expected}");
        let output = engine.read(kind, &["ls", "--filter", &filter, "--format", "{{json .Name}}"], cancel)?;
        for name in crate::docker::parsers::resource_names(&output, kind) {
            if name? == expected {
                return Err(conflict.into());
            }
        }
        Ok(())
    })
}

impl JobEngine<'_> {
    fn prepare_submission(&self, queue: &mut JobQueue, direct: bool) -> io::Result<(JobTarget, Machine)> {
        let machine = match self {
            Self::Local(_) => Machine::Local,
            Self::Ssh(engine) => Machine::Remote(engine.host.id.clone()),
        };
        let audited = direct && matches!(self, Self::Local(target) if target.access == crate::docker::sudo::Access::Direct);
        queue.check_submission(matches!(machine, Machine::Remote(_)), audited)?;
        Ok((self.job_target(), machine))
    }
}

impl JobQueue {
    pub(in crate::docker) fn submit_create(
        &mut self,
        engine: &super::super::Engine,
        args: Vec<String>,
        environment: zeroize::Zeroizing<String>,
    ) -> io::Result<Job> {
        let argv = args.iter().map(String::as_str).collect::<Vec<_>>();
        let timeout = Duration::from_secs(90);
        if environment.is_empty() {
            return self.submit_checked(engine.job_engine(), "container", &argv, timeout, JobOutput::Hidden, None);
        }
        let destination = engine.job_engine().prepare_submission(self, false)?;
        let details = JobDetails::from_args("container", &argv);
        let request = super::super::create::EnvironmentCreate {
            engine: engine.clone(), args, environment,
        };
        self.enqueue_prepared(
            destination, "create", details, timeout, JobOutput::Hidden, None, Task::Create(request),
        )
    }

    pub(in crate::docker) fn submit_checked(
        &mut self,
        engine: JobEngine<'_>,
        operation: &'static str,
        args: &[&str],
        timeout: Duration,
        output: JobOutput,
        preflight: Option<Preflight>,
    ) -> io::Result<Job> {
        let destination = engine.prepare_submission(self, preflight.is_none())?;
        let label = if matches!(operation, "container" | "image" | "volume" | "network") {
            args.first().copied().unwrap_or(operation)
        } else {
            operation
        };
        self.enqueue_prepared(
            destination, label, JobDetails::from_args(operation, args), timeout, output, preflight,
            Task::Command(engine.prepare(operation, args)),
        )
    }

    pub(in crate::docker) fn submit_login(
        &mut self,
        engine: JobEngine<'_>,
        args: &[&str],
        secret: zeroize::Zeroizing<String>,
    ) -> io::Result<Job> {
        let destination = engine.prepare_submission(self, false)?;
        self.enqueue_prepared(
            destination, "login", JobDetails::from_args("login", args), Duration::from_secs(45),
            JobOutput::Hidden, None,
            Task::Login(engine.prepare("login", args), secret, engine.target().access.clone()),
        )
    }

    pub(in crate::docker) fn submit_archive(
        &mut self,
        engine: JobEngine<'_>,
        archive: super::super::archives::Archive,
    ) -> io::Result<Job> {
        let destination = engine.prepare_submission(self, false)?;
        self.enqueue_prepared(
            destination, archive.operation(), archive.job_details(), Duration::from_secs(1200),
            JobOutput::Redact(Vec::new()), None, Task::Archive(archive),
        )
    }

    pub(in crate::docker) fn submit_build(
        &mut self,
        request: super::super::builds::Request,
        check: bool,
    ) -> io::Result<Job> {
        let destination = request.engine.job_engine().prepare_submission(self, false)?;
        self.enqueue_prepared(
            destination, if check { "check Dockerfile" } else { "build" }, request.job_details(),
            Duration::from_secs(1800), JobOutput::Redact(Vec::new()), None, Task::Build(request),
        )
    }

    pub(in crate::docker) fn submit_compose(
        &mut self,
        engine: &super::super::Engine,
        make_command: impl FnOnce() -> Command,
        operation: &str,
        project: &super::super::compose::Project,
        timeout: Duration,
        preflight: Preflight,
    ) -> io::Result<Job> {
        let destination = engine.job_engine().prepare_submission(self, false)?;
        self.enqueue_prepared(
            destination,
            operation,
            JobDetails::new(
                format!("{operation} · {}", project.name),
                Probe::Compose(project.clone()),
            ),
            timeout,
            JobOutput::Hidden,
            Some(preflight),
            Task::Command(make_command()),
        )
    }
}
