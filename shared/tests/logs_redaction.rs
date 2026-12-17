//! No process or remote connection: exercise the producer and the real file sink.
use launcher_core::launcher_logs::{self as logs, Level, Machine, Run, Source, Stream};
use std::{fs, process::Command};

#[test]
fn a_registered_marker_never_reaches_labels_command_metadata_or_saved_output() {
    let directory = tempfile::tempdir().unwrap();
    logs::init(directory.path().to_owned(), Default::default());
    let marker = "synthetic-marker-91";
    let mut command = Command::new(format!("tool-{marker}"));
    command
        .arg(format!("example {marker}"))
        .current_dir(format!("folder-{marker}"));
    let run = Run::remote(
        &command,
        Source::System,
        "stable-id",
        Some(&format!("API {marker}")),
    );
    run.redact_secret(marker);
    run.event(Level::Info, format!("notice {marker}"));
    run.line(Stream::Stdout, &format!("output {marker}"));
    run.finish(None, false);
    logs::flush();

    let rows = logs::snapshot(&Machine::Remote("stable-id".into())).1;
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert_eq!(row.server.as_deref(), Some("API [REDACTED]"));
        assert!(!serde_json::to_string(row.as_ref())
            .unwrap()
            .contains(marker));
    }
    let host = fs::read_dir(directory.path().join("remote"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let saved = fs::read_to_string(host.join("launcher-logs.jsonl")).unwrap();
    assert_eq!(saved.lines().count(), 3);
    assert!(!saved.contains(marker));
}
