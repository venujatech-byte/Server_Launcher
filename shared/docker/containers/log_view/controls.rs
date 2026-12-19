//! Render log display options and export the bounded capture.

use super::{LogView, Ui, page};

impl LogView {
    pub(in crate::docker::containers) fn options(&mut self, ui: &mut Ui) {
        let p = page::theme(ui);
        let caption = "Wrap lines";
        let font = egui::TextStyle::Button.resolve(ui.style());
        let label_width = ui
            .painter()
            .layout_no_wrap(caption.into(), font.clone(), p.text_secondary)
            .size()
            .x;
        let track_width = 27.0;
        let size = egui::vec2(
            label_width + track_width + 22.0,
            ui.spacing().interact_size.y,
        );
        let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
        if response.clicked()
            || (response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
        {
            self.wrap = !self.wrap;
            response.mark_changed();
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Checkbox,
                ui.is_enabled(),
                self.wrap,
                caption,
            )
        });
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            100.0,
            if response.hovered() {
                p.bg_button_hover
            } else {
                p.bg_button
            },
        );
        if response.has_focus() {
            painter.rect_stroke(rect, 100.0, egui::Stroke::new(1.0_f32, p.text_primary));
        }
        let track = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 8.0 + track_width / 2.0, rect.center().y),
            egui::vec2(track_width, 15.0),
        );
        painter.rect_filled(track, 100.0, if self.wrap { p.accent } else { p.bg_input });
        let knob_x = if self.wrap {
            track.right() - 7.5
        } else {
            track.left() + 7.5
        };
        painter.circle_filled(
            egui::pos2(knob_x, track.center().y),
            5.0,
            if self.wrap {
                p.accent_text
            } else {
                p.text_muted
            },
        );
        painter.text(
            egui::pos2(track.right() + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            caption,
            font,
            p.text_primary,
        );

        egui::Frame::none()
            .fill(p.terminal_bg)
            .rounding(100.0)
            .inner_margin(2.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    page::detail_tab(ui, &mut self.raw, false, "Formatted");
                    page::detail_tab(ui, &mut self.raw, true, "Raw");
                });
            });
    }
    pub(in crate::docker::containers) fn download(&mut self, ui: &mut Ui, text: &str) {
        if ui
            .add_enabled(
                !text.is_empty(),
                page::focus_button(egui::Button::new(crate::lucide::DOWNLOAD)),
            )
            .on_hover_text("Save all captured logs")
            .on_disabled_hover_text("No logs have been captured yet.")
            .clicked()
        {
            if let Some(path) = crate::file_picker::FileDialog::new()
                .set_file_name("container.log")
                .save_file()
            {
                use std::io::Write;
                self.export_error = std::fs::File::create_new(path)
                    .and_then(|mut file| file.write_all(text.as_bytes()))
                    .err()
                    .map(|error| format!("Could not save logs: {error}"));
            }
        }
    }
}
