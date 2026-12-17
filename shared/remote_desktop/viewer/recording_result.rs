impl Viewer {
    fn show_recording_result(&mut self, ctx: &egui::Context) {
        if let Some(result) = &self.recording_result {
            let mut open = true;
            let title = match result {
                Ok(path) => recording_result_label(self.recording_format, path.is_dir()),
                Err(_) => "Recording failed",
            };
            egui::Area::new(egui::Id::new("remote_recording_result"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 48.0))
                .movable(false)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).rounding(12.0)
                        .inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                        ui.set_width((ctx.screen_rect().width() - 48.0).clamp(160.0, 360.0));
                        ui.horizontal(|ui| {
                            ui.strong(title);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                open = !ui.button(crate::lucide::X).on_hover_text("Dismiss").clicked();
                            });
                        });
                        ui.add_space(6.0);
                        match result {
                            Ok(path) => ui.add(egui::Label::new(path.to_string_lossy()).wrap().selectable(true)),
                            Err(error) => ui.label(error),
                        };
                    });
                });
            if !open {
                self.recording_result = None;
            }
        }
    }
}

fn recording_result_label(
    format: crate::config::RemoteRecordingFormat,
    is_directory: bool,
) -> &'static str {
    match (format, is_directory) {
        (crate::config::RemoteRecordingFormat::PngSequence, _) => "PNG sequence saved to",
        (_, true) => "FFmpeg unavailable. PNG frames saved to",
        (_, false) => "Recording saved to",
    }
}

#[cfg(test)]
#[test]
fn recording_result_distinguishes_selected_png_from_fallback() {
    use crate::config::RemoteRecordingFormat::{Mp4, PngSequence};

    assert_eq!(
        recording_result_label(PngSequence, true),
        "PNG sequence saved to"
    );
    assert_eq!(
        recording_result_label(Mp4, true),
        "FFmpeg unavailable. PNG frames saved to"
    );
    assert_eq!(recording_result_label(Mp4, false), "Recording saved to");
}
