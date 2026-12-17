//! Check container table geometry.

use super::*;

#[test]
fn container_columns_reserve_room_for_the_menu() {
    for available in [160.0, 224.0, 353.0, 354.0, 498.0, 499.0, 620.0] {
        let columns = columns(available, 8.0);
        let used = columns.iter().filter(|width| **width > 0.0).count();
        assert!(columns.iter().sum::<f32>() + used as f32 * 8.0 + 56.0 <= available + 0.01);
        assert!(columns[0] >= 72.0);
    }
}

#[test]
fn container_cells_center_single_and_two_line_values() {
    egui::__run_test_ui(|ui| {
        page::match_widgets(ui);
        let body = ui.text_style_height(&egui::TextStyle::Body);
        let small = ui.text_style_height(&egui::TextStyle::Small);
        let two_lines = (body + small + 2.0).ceil();
        page::table_row(
            ui,
            "test",
            "Container",
            0,
            false,
            true,
            two_lines + 6.0,
            |ui| {
                let middle = ui.available_rect_before_wrap().center().y;
                let text = page::column(ui, 100.0, two_lines, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let name = ui.label("Container").rect;
                    let uptime = ui.small("Up 3 days").rect;
                    name.union(uptime)
                });
                let image = page::table_label(ui, 100.0, egui::Label::new("Image"));
                assert!((text.center().y - middle).abs() <= 1.0);
                assert!((image.rect.center().y - middle).abs() <= 1.0);
            },
        );
    });
}
