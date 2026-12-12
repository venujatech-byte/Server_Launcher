//! Prepare Docker job commands, input, deadlines and preflight checks.

use super::*;

pub(in crate::docker) fn unused_name(
    engine: crate::docker::Engine, kind: &'static str, name: &str, conflict: &'static str,
) -> Preflight {
    let expected = name.to_owned();
    Box::new(move || {
        let filter = format!("name={expected}");
        let output = engine.read(kind, &["ls", "--filter", &filter, "--format", "{{json .Name}}"])?;
        for name in crate::docker::parsers::resource_names(&output, kind) {
            if name? == expected {
                return Err(conflict.into());
            }
        }
        Ok(())
    })
}

impl JobQueue {
    pub(in crate::docker) fn submit_create(
        &mut self,
        engine: &super::super::Engine,
        args: Vec<String>,
        environment: zeroize::Zeroizing<String>,
    ) -> io::Result<Job> {
        let argv = args.iter().map(String::as_str).collect::<Vec<_>>();
        let input = if environment.is_empty() {
            Input::None
        } else {
            Input::Create(super::super::create::EnvironmentCreate {
                engine: engine.clone(),
                args: args.clone(),
                environment,
            })
        };
        self.enqueue(
            engine.job_engine(),
            "container",
            &argv,
            Duration::from_secs(90),
            JobOutput::Hidden,
            None,
            input,
        )
    }

    pub fn submit(
        &mut self,
        engine: JobEngine<'_>,
        operation: &'static str,
        args: &[&str],
        timeout: Duration,
        output: JobOutput,
    ) -> io::Result<Job> {
        self.submit_checked(engine, operation, args, timeout, output, None)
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
        self.enqueue(
            engine,
            operation,
            args,
            timeout,
            output,
            preflight,
            Input::None,
        )
    }

    pub(in crate::docker) fn submit_login(
        &mut self,
        engine: JobEngine<'_>,
        args: &[&str],
        secret: zeroize::Zeroizing<String>,
    ) -> io::Result<Job> {
        let access = match &engine {
            JobEngine::Local(target) => &target.access,
            JobEngine::Ssh(ssh) => &ssh.endpoint.access,
        }.clone();
        self.enqueue(
            engine,
            "login",
            args,
            Duration::from_secs(45),
            JobOutput::Hidden,
            None,
            Input::Login(secret, access),
        )
    }

    pub(in crate::docker) fn submit_archive(
        &mut self,
        engine: JobEngine<'_>,
        archive: super::super::archives::Archive,
    ) -> io::Result<Job> {
        self.enqueue(
            engine,
            archive.operation(),
            &[],
            Duration::from_secs(1200),
            JobOutput::Redact(Vec::new()),
            None,
            Input::Archive(archive),
        )
    }

    pub(in crate::docker) fn submit_build(
        &mut self,
        engine: JobEngine<'_>,
        request: super::super::builds::Request,
        check: bool,
    ) -> io::Result<Job> {
        self.enqueue(
            engine,
            if check { "check Dockerfile" } else { "build" },
            &[],
            Duration::from_secs(1800),
            JobOutput::Redact(Vec::new()),
            None,
            Input::Build(request),
        )
    }

    fn enqueue(
        &mut self,
        engine: JobEngine<'_>,
        operation: &'static str,
        args: &[&str],
        timeout: Duration,
        output: JobOutput,
        preflight: Option<Preflight>,
        input: Input,
    ) -> io::Result<Job> {
        let remote = matches!(engine, JobEngine::Ssh(_));
        let (target, command) = engine.prepare(operation, args);
        let label = if matches!(operation, "container" | "image" | "volume" | "network") {
            args.first().copied().unwrap_or(operation)
        } else {
            operation
        };
        let details = match &input {
            Input::Build(request) => request.job_details(),
            Input::Archive(archive) => archive.job_details(),
            _ => JobDetails::from_args(operation, args),
        };
        self.enqueue_prepared(
            target, remote, command, label, details, timeout, output, preflight, input,
        )
    }

    pub(in crate::docker) fn submit_compose(
        &mut self,
        engine: &super::super::Engine,
        command: Command,
        operation: &str,
        project: &super::super::compose::Project,
        timeout: Duration,
        preflight: Preflight,
    ) -> io::Result<Job> {
        self.enqueue_prepared(
            engine.job_target(),
            matches!(engine, super::super::Engine::Remote(_)),
            command,
            operation,
            JobDetails::new(
                format!("{operation} · {}", project.name),
                Probe::Compose(project.clone()),
            ),
            timeout,
            JobOutput::Hidden,
            Some(preflight),
            Input::None,
        )
    }
}
