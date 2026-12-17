//! Run in its own process: the app has one global logger.
use launcher_core::launcher_logs::{self as logs, Level, Machine, Source};
use std::time::Duration;

#[test]
fn refresh_recovers_saved_rows_beyond_the_ring_without_crossing_machines() {
    let folder = tempfile::tempdir().unwrap();
    logs::init(folder.path().to_owned(), Default::default());
    logs::record_remote(Level::Info, Source::System, "host", None, "remote event");
    for row in 0..=5_000 {
        logs::record(Level::Info, Source::System, None, format!("event {row}"));
    }
    logs::flush();
    let local = Machine::Local;
    assert_eq!(logs::snapshot(&local).1.len(), 5_000);
    assert!(logs::history_due(&local));

    let refresh = || {
        logs::request_history(&local, None)
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        logs::snapshot(&local).1
    };
    let rows = refresh();
    assert_eq!(rows.len(), 5_001);
    assert_eq!(rows[0].message, "event 0");
    assert!(rows.iter().all(|row| row.machine.as_ref() == Some(&local)));
    assert!(!logs::history_due(&local));

    logs::release_history(&local);
    logs::flush();
    assert_eq!(logs::snapshot(&local).1.len(), 5_000);
    assert_eq!(refresh().len(), 5_001);

    // A ring of live-only rows can evict a single saved row. Do not wait
    // for an entire ring of *saved* rows, or keep reading unchanged files.
    logs::configure(logs::LogSettings {
        min_level: Level::Error,
        ..Default::default()
    });
    logs::record(Level::Error, Source::System, None, "saved issue");
    for round in 0..2 {
        for _ in 0..5_000 {
            logs::record(Level::Info, Source::System, None, "live only");
        }
        logs::flush();
        assert_eq!(logs::history_due(&local), round == 0);
        let rows = refresh();
        assert_eq!(rows.len(), 10_002);
        assert_eq!(
            rows.iter().filter(|e| e.message == "saved issue").count(),
            1
        );
        assert_eq!(
            rows.iter().filter(|e| e.message == "live only").count(),
            5_000
        );
    }

    let pending = logs::request_history(&local, None);
    logs::clear_scope(&local);
    logs::flush();
    // Clearing can race the read. Neither a late reply nor a subsequent
    // refresh may restore the old scope or clear the other machine.
    assert!(!matches!(
        pending.recv_timeout(Duration::from_secs(10)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(logs::snapshot(&local).1.is_empty());
    assert!(refresh().is_empty());
    assert_eq!(logs::snapshot(&Machine::Remote("host".into())).1.len(), 1);
}
