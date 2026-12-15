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

#[test]
fn formatted_entries_center_their_fields_and_expand_the_original_line() {
    use egui::{epaint::Shape, Event, Pos2, Rect};
    for (width, wrap, badge, body, message) in [
        (
            620.0,
            false,
            "LOG",
            "2026/12/12 16:50:47 [notice] ready",
            "2026/12/12 16:50:47 [notice] ready",
        ),
        (
            320.0,
            false,
            "ERROR",
            r#"{"level":"error","msg":"failed"}"#,
            "failed",
        ),
        (
            320.0,
            true,
            "ERROR",
            r#"{"level":"error","context":"DB","msg":"long response that should wrap inside this narrow log panel"}"#,
            "long response that should wrap inside this narrow log panel",
        ),
    ] {
        let ctx = egui::Context::default();
        crate::lucide::setup_lucide_font(&ctx);
        let mut logs = LogView::default();
        let raw = format!("2026-12-12T16:50:47.392000Z {body}");
        logs.load_lines(&raw.as_str().into());
        logs.update_filter();
        logs.wrap = wrap;
        let mut render = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 490.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        page::match_widgets(ui);
                        logs.body(ui, false, false);
                    });
                },
            )
        };
        let position = |frame: &egui::FullOutput, label: &str| {
            frame
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    Shape::Text(t) if t.galley.job.text == label && !t.galley.elided => {
                        let rect = Rect::from_min_size(t.pos, t.galley.size());
                        assert!(
                            item.clip_rect.expand(1.0).contains_rect(rect),
                            "{label} clipped"
                        );
                        Some((rect, t.galley.rows.len()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label} at {width}pt"))
        };
        let row = render(vec![]);
        let (time, lines) = position(&row, "16:50:47.392");
        assert_eq!(lines, 1, "timestamp split across lines");
        let severity = position(&row, badge).0;
        let (msg, lines) = position(&row, message);
        let arrow = position(&row, crate::lucide::CHEVRON_RIGHT).0;
        assert_eq!(lines > 1, wrap);
        for field in [time, severity, arrow] {
            assert!(
                (field.center().y - msg.center().y).abs() < 2.0,
                "misaligned: {field:?} beside {msg:?} at {width}pt"
            );
        }
        assert!(time.right() < severity.left() && msg.right() < arrow.left());
        if wrap {
            let context = position(&row, "DB").0;
            assert!(severity.right() < context.left() && context.right() < msg.left());
        } else {
            assert!(
                (0.0..25.0).contains(&(msg.left() - severity.right())),
                "empty context took space"
            );
        }
        let pos = if wrap { msg.center() } else { arrow.center() };
        render(vec![Event::PointerMoved(pos)]);
        let button = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![button(true)]);
        let expanded = render(vec![button(false)]);
        assert!(position(&expanded, &raw).0.top() > msg.bottom());
        assert_eq!(logs.raw_text(), raw);
    }
}
