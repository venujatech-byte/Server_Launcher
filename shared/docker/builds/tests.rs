//! Regression tests for build commands, output, and SSH staging.

use super::*;
use super::progress::Capture;

fn update_progress(progress: &Arc<Mutex<Progress>>, text: &str) {
    Capture::default().read(&mut text.as_bytes(), text.len() as u64, progress, true).unwrap();
}

fn parse_progress(raw: &str, show: bool) -> (String, Option<(usize, usize)>) {
    let mut capture = Capture::default();
    let progress = Arc::new(Mutex::new(Progress { show_job_output: show, ..Progress::default() }));
    capture.read(&mut raw.as_bytes(), raw.len() as u64, &progress, true).unwrap();
    let log = progress.lock().unwrap().job_output.as_deref().unwrap_or_default().to_owned();
    (log, capture.counts())
}
#[cfg(unix)]
use super::runner::remote_recipe_setup;
use super::spec::{normalize_dockerfile, valid_dockerfile};

#[test]
fn opening_existing_dockerfile_keeps_local_upload_selected() {
    let mut builds = Builds::default();
    builds.open_existing("local project".into(), "app:dev".into(), true);
    assert!(builds.open && builds.draft.upload);
    assert_eq!(builds.draft.directory, "local project");
    assert!(builds.manifest.is_none());

    builds.open_existing("/remote/project".into(), "app:dev".into(), false);
    assert!(builds.open && !builds.draft.upload);
    assert_eq!(builds.draft.directory, "/remote/project");
}

#[test]
fn build_command_keeps_options_and_paths_separate() {
    let spec = BuildSpec {
        dockerfile: "some folder/Dockerfile".into(),
        tag: "fixture:dev".into(),
        pull: true,
        ..BuildSpec::default()
    };
    let engine = Engine::Local(super::super::EngineTarget::new("default").unwrap());
    let command = spec.command(&engine, "rawjson", false);
    assert!(command
        .argv()
        .windows(2)
        .any(|pair| pair == ["--file", "some folder/Dockerfile"]));
    assert!(command.argv().iter().any(|arg| arg == "--load"));
    assert!(command.argv().iter().any(|arg| arg == "--pull"));
    assert!(!valid_dockerfile("../outside"));
}

#[test]
fn windows_project_paths_use_the_same_relative_name_in_the_manifest_and_build() {
    assert_eq!(
        normalize_dockerfile(r".\docker files\Dockerfile", true).as_deref(),
        Some("docker files/Dockerfile"),
    );
    assert_eq!(
        normalize_dockerfile("./docker files/Dockerfile", false).as_deref(),
        Some("docker files/Dockerfile"),
    );
    assert!(normalize_dockerfile(r".\Dockerfile", false).is_none());
    assert!(normalize_dockerfile(r"..\Dockerfile", true).is_none());
    assert!(normalize_dockerfile(r"C:\Dockerfile", true).is_none());
    assert!(normalize_dockerfile(r"\\host\share\Dockerfile", true).is_none());
}

#[test]
fn progress_accepts_structured_vertices_and_plain_output() {
    assert_eq!(
        parse_progress("{\"vertexes\":[{\"name\":\"COPY . .\",\"cached\":true}]}\nplain", true).0,
        "Cached · COPY . .\nplain\n"
    );
    assert_eq!(
        parse_progress(r#"{"vertexes":[{"name":"[1/2] RUN npm ci","started":"2026-01-01T00:00:00Z","completed":"2026-01-01T00:00:02.5Z"}]}"#, true).0,
        "Done · [1/2] RUN npm ci\tElapsed 2.5s\n"
    );
}

#[test]
fn a_canceled_buildx_probe_stops_before_launch() {
    let engine = Engine::Local(crate::docker::EngineTarget::new("fixture").unwrap());
    let cancel = AtomicBool::new(true);
    assert_eq!(BuildxFeatures::probe(&engine, &cancel).err().as_deref(), Some("Docker read canceled."));
}

#[test]
fn buildx_help_gates_check_and_falls_back_to_plain_progress() {
    let modern = BuildxFeatures::from_help(
        "Usage: docker buildx build [OPTIONS] PATH\n  --check  Run checks\n  --progress string (plain, rawjson)",
    ).unwrap();
    assert!(modern.check);
    assert_eq!(modern.progress, "rawjson");
    let older = BuildxFeatures::from_help(
        "Usage: docker buildx build [OPTIONS] PATH\n  --check-unrelated\n  --progress string (auto, plain)",
    ).unwrap();
    assert!(!older.check);
    assert_eq!(older.progress, "plain");
    assert!(BuildxFeatures::from_help("Usage: docker [OPTIONS] COMMAND").is_none());
}

#[test]
fn plain_build_progress_reports_the_last_redacted_line_in_jobs() {
    let progress = Arc::new(Mutex::new(Progress {
        show_job_output: true,
        ..Progress::default()
    }));
    update_progress(
        &progress,
        "#1 Reading context\nAuthorization: Bearer fixture-secret\n",
    );
    let progress = progress.lock().unwrap();
    assert_eq!(progress.summary.as_deref(), Some("#1 Reading context"));
    assert!(!progress.job_output.as_deref().unwrap().contains("fixture-secret"));
}

#[test]
fn build_tail_drops_partial_credentials_but_keeps_complete_lines() {
    let progress = Arc::new(Mutex::new(Progress {
        show_job_output: true,
        ..Progress::default()
    }));
    let mut data = b"Authorization: ".to_vec();
    data.resize(LOG_LIMIT as usize, b'x');
    data.extend_from_slice(b"exposed-value\nready\n");
    let len = data.len() as u64;
    Capture::default().read(&mut io::Cursor::new(data), len, &progress, true).unwrap();
    let progress = progress.lock().unwrap();
    assert_eq!(progress.job_output.as_deref(), Some("ready\n"));
    assert_eq!(progress.summary.as_deref(), Some("ready"));
}

#[test]
fn build_progress_waits_for_a_complete_record_or_exit() {
    let progress = Arc::new(Mutex::new(Progress {
        show_job_output: true,
        ..Progress::default()
    }));
    let mut data = io::Cursor::new(b"ready\nfinal step");
    let len = data.get_ref().len() as u64;
    let mut capture = Capture::default();
    capture.read(&mut data, len, &progress, false).unwrap();
    assert_eq!(progress.lock().unwrap().summary.as_deref(), Some("ready"));
    capture.read(&mut data, 0, &progress, true).unwrap();
    assert_eq!(progress.lock().unwrap().summary.as_deref(), Some("final step"));
}

#[test]
fn builds_with_secret_files_do_not_retain_build_output() {
    let progress = Arc::new(Mutex::new(Progress::default()));
    update_progress(&progress, "arbitrary-value-printed-by-a-build-step\n");
    let progress = progress.lock().unwrap();
    assert!(progress.job_output.is_none());
}

#[test]
fn dockerize_progress_only_reaches_the_bound_console() {
    let owner = Arc::new(Mutex::new(std::collections::VecDeque::new()));
    let other = Arc::new(Mutex::new(std::collections::VecDeque::<
        crate::service::LogEntry,
    >::new()));
    let progress = Arc::new(Mutex::new(Progress {
        show_job_output: true,
        console: Some((
            Arc::downgrade(&owner),
            "fixture@example.invalid:2222 · rootless".into(),
        )),
        ..Progress::default()
    }));
    let text = r#"{"vertexes":[{"digest":"fixture","cached":true}]}"#;
    update_progress(&progress, text);
    update_progress(&progress, text);
    let logs = owner.lock().unwrap();
    assert_eq!(logs.len(), 1);
    assert!(logs[0]
        .text
        .starts_with("[Dockerize · fixture@example.invalid:2222 · rootless] "));
    assert!(other.lock().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn ssh_recipe_uses_a_private_stage_and_preserves_project_files() {
    let root = tempfile::Builder::new()
        .prefix("project's files ")
        .tempdir()
        .unwrap();
    let existing = root.path().join("Dockerfile");
    std::fs::write(&existing, "original\n").unwrap();
    std::fs::write(root.path().join(".dockerignore"), "custom.txt\n").unwrap();
    let recipe = super::super::dockerize_templates::Recipe {
        dockerfile: "FROM scratch\n# $HOME and quotes ' \"\n".into(),
        ignore: "**/.env*\n".into(),
        compose: None,
        warning: None,
    };
    let script = format!("{}\nprintf '%s\\n' \"$stage\"; cat -- \"$stage/Dockerfile\" \"$stage/Dockerfile.dockerignore\"", remote_recipe_setup(root.path().to_str().unwrap(), &recipe));
    let output = Command::new("sh").args(["-c", &script]).output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let (stage, files) = stdout.split_once('\n').unwrap();
    assert_eq!(
        files,
        format!(
            "{}custom.txt\n\n{}\nDockerfile\nDockerfile.dockerignore\n.dockerignore\n",
            recipe.dockerfile, recipe.ignore
        )
    );
    assert!(!Path::new(stage).exists());
    assert_eq!(std::fs::read_to_string(existing).unwrap(), "original\n");
}

#[test]
fn hidden_build_output_counts_each_vertex_without_retaining_log_text() {
    let (log, counts) = parse_progress(
        concat!(
            r#"{"vertexes":[{"digest":"one","name":"fixture-secret"}]}"#, "\n",
            r#"{"vertexes":[{"digest":"one","cached":true},{"digest":"two"}]}"#, "\n",
            "fixture-secret",
        ),
        false,
    );
    assert_eq!(counts, Some((1, 2)));
    assert!(log.is_empty());
}

#[test]
fn history_index_reuses_unchanged_filters_and_observes_job_revisions() {
    let mut visible = page::FilteredIndex::<(Option<JobState>, u64)>::default();
    let running = Some(JobState::Running);
    let rows = [JobState::Queued, JobState::Running];
    assert!(visible.update("", (running, 1), rows, |state, (filter, _), _| Some(state) == filter));
    assert_eq!(visible.rows, [1]);
    assert!(!visible.update("", (running, 1), rows, |_, _, _| unreachable!()));
    assert!(visible.update("", (running, 2), rows, |_, _, _| false));
    assert!(visible.rows.is_empty());
    visible.invalidate();
    assert!(visible.update("", (running, 2), rows, |_, _, _| true));
    assert_eq!(visible.rows, [0, 1]);
}

#[test]
fn build_key_redaction_survives_poll_and_window_boundaries() {
    let progress = Arc::new(Mutex::new(Progress {
        show_job_output: true,
        ..Progress::default()
    }));
    let mut capture = Capture::default();
    let header = b"-----BEGIN PRIVATE KEY-----\n";
    capture.read(&mut &header[..], header.len() as u64, &progress, false).unwrap();
    let mut body = "key-material\n".repeat(LOG_LIMIT as usize / 10);
    body.push_str("-----END PRIVATE KEY-----\nready\n");
    capture.read(&mut body.as_bytes(), body.len() as u64, &progress, true).unwrap();
    let state = progress.lock().unwrap();
    assert_eq!(state.job_output.as_deref(), Some("[redacted]\nready\n"));
    assert_eq!(state.summary.as_deref(), Some("ready"));
}

#[test]
fn encoded_build_key_stays_hidden_across_records() {
    use base64::Engine as _;
    let raw = ["-----BEGIN PRIVATE KEY-----", "key-material", "-----END PRIVATE KEY-----", "ready"]
        .map(|line| {
            let data = base64::engine::general_purpose::STANDARD.encode(line);
            serde_json::json!({"logs": [{"data": data}]}).to_string()
        }).join("\n");
    assert_eq!(parse_progress(&raw, true).0, "[redacted]\nready\n");
}

#[test]
fn rebuild_never_substitutes_a_disk_dockerfile_for_a_generated_recipe() {
    let disk = BuildSpec::default();
    let generated = BuildSpec { generated: true, ..BuildSpec::default() };
    for state in [JobState::Succeeded, JobState::Failed, JobState::Canceled] {
        assert!(disk.can_reopen(state));
        assert!(!generated.can_reopen(state));
    }
    assert!(!disk.can_reopen(JobState::Unknown));
}
