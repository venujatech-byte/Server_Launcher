//! Docker workspace and table layout regression tests.

mod connection;

use super::*;
use super::connection::show_failure;
use crate::docker::ProbeFailure;

#[test]
fn borderless_docker_button_draws_an_outline_only_when_focused() {
    let context = egui::Context::default();
    let input = || egui::RawInput { focused: true, ..Default::default() };
    let draw = |ctx: &egui::Context, focus: bool| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let response = ui.add(focus_button(primary(ui, "Fixture")));
            if focus {
                response.request_focus();
            }
        });
    };
    let before = context.run(input(), |ctx| draw(ctx, true));
    let focused = context.run(input(), |ctx| draw(ctx, false));
    let ring = |output: egui::FullOutput| output.shapes.into_iter().any(|entry| {
        matches!(entry.shape, egui::Shape::Rect(rect) if rect.stroke.width == 1.5)
    });
    assert!(!ring(before));
    assert!(ring(focused));
}

#[test]
fn table_matches_recompute_only_after_filter_or_snapshot_changes() {
    let mut visible = FilteredIndex::<bool>::default();
    assert!(visible.update("ABC", true, &["abc", "other"], |row, _, query| *row == query));
    assert_eq!(visible.rows, [0]);
    assert!(!visible.update("ABC", true, &["abc"], |_, _, _| unreachable!()));
    visible.invalidate();
    assert!(visible.update("ABC", true, &["other", "abc"], |row, _, query| *row == query));
    assert_eq!(visible.rows, [1]);
}

#[test]
fn docker_dialog_uses_the_application_palette_and_modal_tint() {
    let ctx = egui::Context::default();
    let palette = crate::theme::ThemeMode::default().palette();
    set_theme(&ctx, &palette);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let _ = ctx.run(input.clone(), |ctx| {
        dialog(ctx, "docker-style-test", "Docker").show(ctx, |ui| {
            dialog_style(ui);
            assert_eq!(ui.visuals().extreme_bg_color, palette.bg_input);
            assert_eq!(ui.spacing().interact_size.y, 29.0);
        });
    });
    let input = egui::RawInput { time: Some(1.0), ..input };
    let output = ctx.run(input, |ctx| {
        dialog(ctx, "docker-style-test", "Docker").show(ctx, |ui| {
            dialog_style(ui);
            ui.label("Dialog content");
        });
    });
    assert!(output.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Rect(rect) if rect.fill == crate::modals::MODAL_BACKDROP_TINT)
    }));
}

#[test]
fn ssh_permission_error_and_refresh_stay_at_the_top() {
    let host: SshRemoteHost = serde_json::from_value(serde_json::json!({
        "id": "cloud",
        "name": "Google cloud",
        "host": "example.invalid"
    }))
    .unwrap();
    let ctx = egui::Context::default();
    let mut page = DockerPage {
        target: crate::docker::ssh_engine::profile_binding(&host),
        connection: Some(show_failure(ProbeFailure::PermissionDenied(String::new()))),
        ..Default::default()
    };
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1301.0, 646.0),
        )),
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            page.render(ui, &host.id, std::slice::from_ref(&host));
        });
    });
    let text_rect = |label: &str| {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    };
    let title = text_rect("Docker");
    let refresh = text_rect(&format!("{}  Refresh", crate::lucide::REFRESH_CW));
    let message = text_rect("The selected account cannot access the Docker socket.");
    assert!((refresh.top() - title.top()).abs() < 12.0);
    assert!(refresh.left() > 1200.0);
    assert!(message.top() >= refresh.bottom() && message.top() < title.top() + 70.0);
}

#[test]
fn table_columns_stay_fixed_for_different_label_lengths() {
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut positions = Vec::new();
            for name in ["db", "long-project-name"] {
                ui.horizontal(|ui| {
                    column(ui, 180.0, 0.0, |ui| { ui.label(name); });
                    positions.push(table_label(ui, 100.0, egui::Label::new("Running")).rect.left());
                });
            }
            assert_eq!(positions[0], positions[1]);
        });
    });
}

#[test]
fn resource_panes_stay_inside_the_workspace_and_stack_when_narrow() {
    for (width, wide) in [(460.0, false), (1301.0, true)] {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 646.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let bounds = ui.available_rect_before_wrap();
                let tabs = egui::Rect::from_min_size(bounds.min, egui::vec2(300.0, 31.0));
                ui.add_space(tabs.height());
                let mut list_rect = egui::Rect::NOTHING;
                resource_panes(ui, Some(tabs), |pane_ui, pane| {
                    let clip = pane_ui.clip_rect();
                    assert!(bounds.contains_rect(clip));
                    assert!(!pane_ui.layout().is_horizontal());
                    let initial_height = pane_ui.available_height();
                    pane_ui.label("Resource controls");
                    assert!(pane_ui.available_height() < initial_height);
                    match pane {
                        Pane::List => list_rect = clip,
                        Pane::Detail if wide => {
                            assert!(list_rect.right() < clip.left());
                            assert_eq!(clip.top(), tabs.top());
                            assert_eq!(clip.bottom(), list_rect.bottom());
                        }
                        Pane::Detail => assert!(list_rect.bottom() < clip.top()),
                    }
                });
            });
        });
    }
}

#[test]
fn docker_row_body_and_action_have_independent_click_targets() {
    let ctx = egui::Context::default();
    let mut body = egui::Pos2::ZERO;
    let mut action = egui::Pos2::ZERO;
    let mut row_clicks = 0;
    let mut action_clicks = 0;
    let mut frame = |events| {
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(350.0);
                let row_start = ui.available_rect_before_wrap().min;
                if table_row(ui, "fixture", "Container", 0, false, true, 28.0, |ui| {
                    ui.label("Container");
                    let button = ui.button("Options");
                    action = button.rect.center();
                    action_clicks += usize::from(button.clicked());
                }) {
                    row_clicks += 1;
                }
                body = row_start + egui::vec2(240.0, 15.0);
            });
        });
        (body, action)
    };

    let (body, action) = frame(Vec::new());
    for target in [body, action] {
        frame(vec![egui::Event::PointerMoved(target)]);
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }
    assert_eq!(row_clicks, 1);
    assert_eq!(action_clicks, 1);
}

#[test]
fn selecting_the_active_tab_preserves_the_open_editor() {
    let mut page = DockerPage::default();
    page.create.open = true;
    page.select_tab(View::Containers);
    assert!(page.create.open);
    page.select_tab(View::Images);
    assert!(!page.create.open);
    assert!(page.view == View::Images);
}

#[test]
fn leaving_containers_discards_an_unsubmitted_removal() {
    let mut page = DockerPage::default();
    page.lifecycle.review_fixture_removal();
    page.select_tab(View::Containers);
    assert!(page.lifecycle.has_review());
    page.select_tab(View::Images);
    page.select_tab(View::Containers);
    assert!(!page.lifecycle.has_review());
}
