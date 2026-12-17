//! Render the Raw job tab and cache its error lines for the current report.

use super::{page, OutputReport, Ui};

impl OutputReport {
    pub(super) fn errors(&mut self) -> &str {
        self.errors.get_or_insert_with(|| {
            self.text.lines().filter(|line| {
                let line = line.trim_start().to_ascii_lowercase();
                line.contains("error:") || line.contains("failed") || line.starts_with("error")
            }).collect::<Vec<_>>().join("\n")
        })
    }
}

pub(super) fn raw(ui: &mut Ui, visible: &str, errors_only: bool) {
    let p = page::theme(ui);
    if visible.trim().is_empty() {
        ui.colored_label(
            p.text_muted,
            if errors_only {
                "No error lines in the captured output."
            } else {
                "No job output to show."
            },
        );
    } else {
        page::code(ui, visible);
    }
}

#[cfg(test)]
#[test]
fn filtered_errors_follow_the_output_snapshot() {
    let mut view = super::JobsView::default();
    let _ = view.output_report(None, "info\n Error: a\nFAILED b".into());
    let report = view.output_report.as_mut().unwrap();
    let first = report.errors();
    assert_eq!(first, " Error: a\nFAILED b");
    let ptr = first.as_ptr();
    assert_eq!(report.errors().as_ptr(), ptr);
    let _ = view.output_report(None, "done".into());
    assert!(view.output_report.as_mut().unwrap().errors().is_empty());
}
