//! Shared layout and target-switch regression tests.
use super::*;
use super::connection::{probe_access, show_failure, AccessCheck};
use crate::docker::{sudo::Access, ProbeFailure};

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
fn leaving_docker_cancels_the_pending_probe_and_requests_a_new_check() {
    use std::sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc};
    let (_sender, result) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut page = DockerPage {
        sudo_prompt: true,
        sudo_input: Zeroizing::new("unsubmitted".into()),
        pending: Some(PendingProbe { result, cancel: Arc::clone(&cancel) }),
        ..Default::default()
    };
    page.stop_events();
    assert!(page.hidden);
    page.stop_events();
    assert!(page.sudo_input.is_empty());
    assert!(!page.sudo_prompt);
    assert!(cancel.load(Ordering::Acquire));
    assert!(page.pending.is_none());
    assert!(page.recheck);
}

#[test]
fn only_the_selected_target_restores_its_cached_inventory() {
    let mut page = DockerPage { target: "first".into(), ..Default::default() };
    let engine = |socket| Engine::Local(crate::docker::EngineTarget::endpoint(socket).unwrap());
    page.apply_connection(Connection::Online("first".into(), engine("unix:///first")));
    page.switch_inventory("second".into());
    assert!(page.connection.is_none());
    page.apply_connection(Connection::Online("second".into(), engine("unix:///second")));
    page.switch_inventory("first".into());
    assert!(matches!(&page.connection, Some(Connection::Online(label, _)) if label == "first"));
    assert!(page.events.is_none());
    page.apply_connection(Connection::Online("replacement".into(), engine("unix:///replacement")));
    assert!(matches!(&page.connection, Some(Connection::Online(label, _)) if label == "replacement"));
}

#[test]
fn a_failed_refresh_keeps_only_the_current_verified_snapshot_read_only() {
    let mut page = DockerPage { target: "first".into(), ..Default::default() };
    let engine = Engine::Local(crate::docker::EngineTarget::endpoint("unix:///fixture").unwrap());
    page.apply_connection(Connection::Online("verified".into(), engine));
    page.apply_connection(Connection::Unavailable("SSH unavailable", "Connection lost".into()));
    assert!(matches!(&page.connection, Some(Connection::Online(label, _)) if label == "verified"));
    assert_eq!(page.probe_failure.as_ref().map(|(label, _)| *label), Some("SSH unavailable"));
    assert!(page.events.is_none());
    page.switch_inventory("second".into());
    assert!(page.connection.is_none());
    assert!(page.probe_failure.is_none());
    page.switch_inventory("first".into());
    assert!(matches!(&page.connection, Some(Connection::Online(..))));
    page.apply_connection(Connection::SocketDenied);
    assert!(matches!(&page.connection, Some(Connection::SocketDenied)));
    assert!(page.verified_at.is_none());
}

#[test]
fn removing_an_ssh_profile_drops_its_cached_docker_secret() {
    let host = crate::remote::parse_ssh_config_str("Host fixture\n HostName example.invalid\n User deploy\n",
        std::path::Path::new("/home/testuser")).remove(0);
    let remote = crate::docker::ssh_engine::profile_binding(&host);
    let mut page = DockerPage { target: remote.clone(), ..Default::default() };
    page.verified_at = Some(Instant::now());
    for key in [remote, "local".into()] {
        page.sudo_passwords.insert(key, Secret::new(Zeroizing::new("fixture only".into())).unwrap());
    }
    page.retain_ssh_profiles(std::slice::from_ref(&host));
    assert!(page.sudo_password(Some(&host)).is_some());
    page.retain_ssh_profiles(&[]);
    assert!(page.sudo_password(Some(&host)).is_none());
    assert!(page.sudo_password(None).is_some());
    assert!(page.target.is_empty());
    assert!(page.verified_at.is_none());
}

#[cfg(unix)]
#[test]
fn docker_ssh_queries_reuse_the_profile_socket_until_eviction() {
    let host = crate::remote::parse_ssh_config_str("Host fixture\n HostName example.invalid\n User deploy\n",
        std::path::Path::new("/home/testuser")).remove(0);
    let mut page = DockerPage::default();
    let path = page.ssh_query(Some(&host)).path().unwrap();
    assert_eq!(page.ssh_query(Some(&host)).path().unwrap(), path);
    page.retain_ssh_profiles(&[]);
    assert!(!path.parent().unwrap().exists());
    assert_ne!(page.ssh_query(Some(&host)).path().unwrap(), path);
}

#[test]
fn sudo_is_attempted_only_after_docker_socket_denial() {
    let mut attempts = Vec::new();
    let (result, required) = probe_access(true, AccessCheck::default(), |access| {
        attempts.push(access.clone());
        match access {
            Access::Direct => Connection::SocketDenied,
            _ => Connection::SudoPassword("Required".into()),
        }
    });
    assert_eq!(attempts, [Access::Direct, Access::Sudo]);
    assert!(required && matches!(result, Connection::SudoPassword(_)));

    attempts.clear();
    let (_, required) = probe_access(true, AccessCheck::default(), |access| {
        attempts.push(access);
        Connection::Unavailable("Engine unavailable", "Daemon stopped".into())
    });
    assert_eq!(attempts, [Access::Direct]);
    assert!(!required);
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
