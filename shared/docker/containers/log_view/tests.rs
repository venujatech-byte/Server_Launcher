//! Check log filtering and cached preview parsing.

use super::*;

#[test]
fn log_filter_tracks_level_query_and_capture_changes() {
    let mut logs = LogView {
        lines: [
            r#"{"level":"warn","msg":"Retrying"}"#,
            r#"{"level":"info","msg":"Retrying"}"#,
            "Unrelated entry",
        ].into_iter().map(Line::parse).collect(),
        ..Default::default()
    };
    logs.search = " RETRY ".into();
    logs.update_filter();
    assert_eq!(logs.visible.rows, [0, 1]);
    assert_eq!(logs.raw_text().lines().count(), 2);
    logs.level = Level::Warn;
    logs.update_filter();
    assert_eq!(logs.visible.rows, [0]);
    assert_eq!(logs.raw_text(), r#"{"level":"warn","msg":"Retrying"}"#);
    logs.clear_capture();
    logs.update_filter();
    assert!(logs.visible.rows.is_empty());
    assert_eq!(logs.raw_text(), "");
}

#[test]
fn parsed_preview_lines_follow_the_source_snapshot() {
    let mut view = LogView::default();
    let source: Arc<str> = "first\nsecond".into();
    view.load_lines(&source);
    let first = view.lines.as_ptr();
    view.load_lines(&source);
    assert_eq!(view.lines.as_ptr(), first);
    view.load_lines(&"latest".into());
    assert_eq!(view.lines.len(), 1);
    assert_eq!(view.lines[0].message, "latest");
}
