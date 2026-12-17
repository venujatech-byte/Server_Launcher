#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn sensor_cards_balance_rows_at_breakpoints() {
        assert_eq!(sensor_grid_columns(800.0, 8.0, 5), 3);
        assert_eq!(sensor_grid_columns(800.0, 8.0, 6), 3);
        assert_eq!(sensor_grid_columns(1_400.0, 8.0, 5), 5);
        assert_eq!(sensor_grid_columns(800.0, 8.0, 0), 0);
    }

    #[test]
    fn battery_flow_requires_a_uniform_reported_status() {
        let charging = crate::sensors::BatteryInfo {
            status: "Charging".into(),
            ..Default::default()
        };
        let discharging = crate::sensors::BatteryInfo {
            status: "Discharging".into(),
            ..Default::default()
        };
        assert!(!all_batteries_have_status(&[], "charging"));
        assert!(all_batteries_have_status(&[charging.clone()], "charging"));
        assert!(!all_batteries_have_status(
            &[charging, discharging],
            "charging"
        ));
        assert!(!all_batteries_have_status(
            &[crate::sensors::BatteryInfo::default()],
            "discharging"
        ));
    }

    #[test]
    fn battery_capacity_retention_does_not_infer_new_or_healthy_batteries() {
        let mut battery = crate::sensors::BatteryInfo::default();
        assert_eq!(battery_capacity_retention(&battery), None);
        battery.energy_full_wh = Some(23.0);
        battery.energy_design_wh = Some(47.5);
        assert!((battery_capacity_retention(&battery).unwrap() - 48.421).abs() < 0.01);
        assert_eq!(battery.cycle_count, None);
        battery.energy_design_wh = Some(0.0);
        assert_eq!(battery_capacity_retention(&battery), None);
        battery.health_pct = Some(f32::NAN);
        assert_eq!(battery_capacity_retention(&battery), None);
    }

    #[test]
    fn reported_sensor_history_preserves_missing_samples_and_real_zeroes() {
        assert_eq!(reported_swap_usage(0, 0.0), None);
        assert_eq!(reported_swap_usage(100, 0.0), Some(0.0));
        assert_eq!(reported_swap_usage(100, 101.0), None);
        let now = Instant::now();
        let mut history = VecDeque::new();
        record_sensor_sample(&mut history, now, Some(0.0));
        record_sensor_sample(&mut history, now, Some(99.0));
        record_sensor_sample(&mut history, now + Duration::from_secs(1), Some(f32::NAN));
        record_sensor_sample(&mut history, now + Duration::from_secs(2), Some(12.0));
        assert_eq!(
            history.iter().map(|sample| sample.1).collect::<Vec<_>>(),
            vec![Some(0.0), None, Some(12.0)]
        );
        record_sensor_sample(&mut history, now + Duration::from_secs(63), Some(8.0));
        assert_eq!(
            history.iter().map(|sample| sample.1).collect::<Vec<_>>(),
            vec![Some(8.0)]
        );
        assert_eq!(reported_sensor_value(None, 1), "—");
        assert_eq!(reported_sensor_value(Some(0.0), 1), "0.0");
    }

    #[test]
    fn sudo_retries_resume_after_writes_instead_of_recreating_files() {
        let action = PendingSudoAction::CreateService {
            def: crate::systemd::NewServiceDefinition::default(),
        };
        assert!(matches!(
            action.clone().authenticated_retry(
                "Unit file created, but daemon reload failed: sudo: a password is required"
            ),
            PendingSudoAction::ServiceAction {
                action: "finish-create",
                ..
            }
        ));
        assert!(matches!(
            action.authenticated_retry("sudo: a password is required"),
            PendingSudoAction::CreateService { .. }
        ));
        let dropin = PendingSudoAction::CreateDropIn {
            path: "/x.service.d/override.conf".into(),
            content: "[Service]".into(),
            user_mode: true,
        };
        assert!(matches!(
            dropin.authenticated_retry(
                "Drop-in created, but daemon reload failed: sudo: a password is required"
            ),
            PendingSudoAction::SaveUnitFile {
                user_mode: true,
                ..
            }
        ));
    }

    #[test]
    fn systemd_work_is_isolated_by_host_scope_and_operation() {
        let read = PendingSudoAction::ReadUnitFile {
            path: "/etc/systemd/system/app.service".into(),
            user_mode: false,
        };
        let user_read = PendingSudoAction::ReadUnitFile {
            path: "/etc/systemd/system/app.service".into(),
            user_mode: true,
        };
        let save = PendingSudoAction::SaveUnitFile {
            path: "/etc/systemd/system/app.service".into(),
            content: "draft".into(),
            user_mode: false,
        };
        assert_ne!(read.key(None), read.key(Some("remote")));
        assert_ne!(read.key(None), user_read.key(None));
        assert_ne!(read.key(None), save.key(None));
        let start = PendingSudoAction::ServiceAction {
            unit: "app.service".into(),
            action: "start",
            user_mode: false,
        };
        let stop = PendingSudoAction::ServiceAction {
            unit: "app.service".into(),
            action: "stop",
            user_mode: false,
        };
        assert_eq!(start.key(None), stop.key(None)); // Opposing controls cannot run together.
    }

    #[test]
    fn other_listeners_are_filtered_by_process_ownership_not_port() {
        let pid = std::process::id();
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[sysinfo::Pid::from_u32(pid)]),
            false,
            sysinfo::ProcessRefreshKind::nothing(),
        );
        let listener = crate::scanner::ListenerInfo {
            proto: "TCP".into(),
            port: 5173,
            pid: Some(pid),
            start_marker: None,
            name: "node".into(),
        };
        assert!(!listener_is_managed(&listener, &BTreeSet::new(), &sys));
        assert!(listener_is_managed(&listener, &BTreeSet::from([pid]), &sys));
        assert!(!listener_is_managed(
            &listener,
            &BTreeSet::from([u32::MAX]),
            &sys
        ));
        let unknown = crate::scanner::ListenerInfo {
            pid: None,
            ..listener.clone()
        };
        assert!(!listener_is_managed(&unknown, &BTreeSet::from([pid]), &sys));
        let parent = sys
            .process(sysinfo::Pid::from_u32(pid))
            .unwrap()
            .parent()
            .unwrap()
            .as_u32();
        assert!(listener_is_managed(
            &listener,
            &BTreeSet::from([parent]),
            &sys
        ));
    }

    #[test]
    fn offscreen_rows_reuse_only_matching_measured_heights() {
        let ctx = Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let id = ui.make_persistent_id("measured_row_test");
                let layout = ProcessRowLayout {
                    width: ui.available_width().to_bits(),
                    scale: 1.0_f32.to_bits(),
                    expanded: true,
                    console: true,
                    metrics: None,
                };
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        id,
                        MeasuredProcessRow {
                            layout,
                            height: 240.0,
                        },
                    )
                });
                let start = ui.cursor().min;
                ui.set_clip_rect(egui::Rect::from_min_size(
                    start + egui::vec2(0.0, 600.0),
                    egui::vec2(400.0, 100.0),
                ));
                assert!(!skip_measured_process_row(
                    ui,
                    id,
                    ProcessRowLayout {
                        expanded: false,
                        ..layout
                    }
                ));
                assert!(!skip_measured_process_row(
                    ui,
                    id,
                    ProcessRowLayout {
                        console: false,
                        ..layout
                    }
                ));
                assert!(!skip_measured_process_row(
                    ui,
                    id,
                    ProcessRowLayout {
                        width: 200.0_f32.to_bits(),
                        ..layout
                    }
                ));
                assert_eq!(ui.cursor().min, start);
                assert!(skip_measured_process_row(ui, id, layout));
                assert!(
                    (ui.cursor().min.y - start.y - 240.0 - ui.spacing().item_spacing.y).abs() < 0.5
                );
                ui.set_clip_rect(ui.max_rect());
                assert!(!skip_measured_process_row(ui, id, layout));
            });
        });
    }

    #[test]
    fn console_layout_cache_refreshes_for_content_theme_and_width() {
        let ctx = Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut p = crate::theme::ThemeMode::Dark.palette();
                let mut logs = VecDeque::from([
                    crate::service::LogEntry {
                        timestamp: "12:00:01".into(),
                        text: "first".into(),
                        kind: LogKind::Stdout,
                    },
                    crate::service::LogEntry {
                        timestamp: "12:00:02".into(),
                        text: "middle ".repeat(100).into(),
                        kind: LogKind::Stdout,
                    },
                    crate::service::LogEntry {
                        timestamp: "12:00:03".into(),
                        text: "last".into(),
                        kind: LogKind::Stdout,
                    },
                ]);
                let first = cached_inline_console_galley(ui, 8000, &logs, &p);
                assert!(Arc::ptr_eq(
                    &first,
                    &cached_inline_console_galley(ui, 8000, &logs, &p)
                ));
                logs[1].text = "updated ".repeat(100).into();
                let updated = cached_inline_console_galley(ui, 8000, &logs, &p);
                assert!(!Arc::ptr_eq(&first, &updated));
                assert!(updated.job.text.contains("updated"));
                p.log_stdout = Color32::RED;
                let themed = cached_inline_console_galley(ui, 8000, &logs, &p);
                assert!(!Arc::ptr_eq(&updated, &themed));
                ui.set_width(120.0);
                let narrow = cached_inline_console_galley(ui, 8000, &logs, &p);
                assert!(!Arc::ptr_eq(&themed, &narrow));
                assert!(narrow.rows.len() > themed.rows.len());
            });
        });
    }

    #[test]
    fn long_process_details_do_not_widen_the_card() {
        for width in [260.0, 720.0] {
            let ctx = Context::default();
            let p = crate::theme::ThemeMode::Dark.palette();
            let long_command = "/very/long/process/path/".repeat(80);
            let mut card = egui::Rect::NOTHING;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 300.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::none())
                        .show(ctx, |ui| {
                            card = Frame::none()
                                .inner_margin(egui::Margin::same(12.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label("Command:");
                                        process_detail_value(ui, &long_command, p.text_secondary);
                                    });
                                })
                                .response
                                .rect;
                        });
                },
            );
            assert!(card.right() <= width + 0.5);
        }
    }

    #[test]
    fn console_viewport_keeps_list_height_stable_while_scrolling() {
        let p = crate::theme::ThemeMode::Dark.palette();
        let logs = VecDeque::from([crate::service::LogEntry {
            timestamp: "12:00:00".into(),
            text: "A long console message ".repeat(100).into(),
            kind: LogKind::Stdout,
        }]);
        let mut heights = Vec::new();
        for offset in [0.0, 180.0, 400.0] {
            let ctx = Context::default();
            let mut height = 0.0;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500.0, 300.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::none())
                        .show(ctx, |ui| {
                            let outer = ScrollArea::vertical()
                                .id_salt("console_list_test")
                                .scroll_offset(egui::vec2(0.0, offset))
                                .show(ui, |ui| {
                                    for port in [8000, 8001, 8002] {
                                        let rect =
                                            render_inline_console_output(ui, port, Some(&logs), &p);
                                        assert!((rect.height() - 216.0).abs() < 0.5);
                                    }
                                });
                            height = outer.content_size.y;
                        });
                },
            );
            heights.push(height);
        }
        assert!(heights
            .iter()
            .all(|height| (height - heights[0]).abs() < 0.5));
    }

    #[test]
    fn console_output_preserves_copy_text_and_separates_timestamp_colours() {
        let logs = VecDeque::from([
            crate::service::LogEntry {
                timestamp: "12:00:01".into(),
                text: "ready ✓\ncontinued".into(),
                kind: LogKind::Stdout,
            },
            crate::service::LogEntry {
                timestamp: "12:00:02".into(),
                text: "failed".into(),
                kind: LogKind::Error,
            },
            crate::service::LogEntry {
                timestamp: "12:00:03".into(),
                text: "warning".into(),
                kind: LogKind::Warning,
            },
        ]);
        for mode in crate::theme::ThemeMode::all() {
            let p = mode.palette();
            let job = inline_console_log_layout(&logs, &p);
            assert_eq!(
                job.text,
                "[12:00:01] ready ✓\ncontinued\n[12:00:02] failed\n[12:00:03] warning"
            );
            for (index, message_colour) in [p.log_stdout, p.log_stderr, p.log_warning]
                .into_iter()
                .enumerate()
            {
                assert_eq!(job.sections[index * 2].format.color, p.text_muted);
                assert_eq!(job.sections[index * 2 + 1].format.color, message_colour);
            }
        }
        assert!(inline_console_log_layout(
            &VecDeque::new(),
            &crate::theme::ThemeMode::Dark.palette()
        )
        .text
        .is_empty());
    }

    #[test]
    fn notebook_tabs_keep_equal_width_and_one_baseline_as_count_grows() {
        let p = crate::theme::ThemeMode::Dark.palette();
        for available in [320.0, 800.0, 1200.0] {
            for count in [1, 4, 8, 20, 60] {
                for active_index in [0, count - 1] {
                    let ctx = Context::default();
                    let mut rects = Vec::new();
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(available, 100.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .frame(Frame::none())
                                .show(ctx, |ui| {
                                    let (width, gap) =
                                        notebook_tab_metrics(ui.available_width(), count);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        for index in 0..count {
                                            let mut label = egui::text::LayoutJob::default();
                                            label.append(
                                                "A long server name that must truncate",
                                                0.0,
                                                egui::TextFormat {
                                                    font_id: egui::FontId::proportional(12.0),
                                                    color: p.text_primary,
                                                    ..Default::default()
                                                },
                                            );
                                            rects.push(
                                                ui.push_id(index, |ui| {
                                                    render_notebook_tab(
                                                        ui,
                                                        label,
                                                        width,
                                                        index == active_index,
                                                        &p,
                                                    )
                                                })
                                                .inner
                                                .rect,
                                            );
                                        }
                                    });
                                });
                        },
                    );
                    assert_eq!(rects.len(), count);
                    for rect in &rects {
                        assert!((rect.width() - rects[0].width()).abs() < 0.1);
                        assert!((rect.top() - rects[0].top()).abs() < 0.1);
                        assert!((rect.height() - 28.0).abs() < 0.1);
                        assert!(rect.left() >= -0.1 && rect.right() <= available + 0.5);
                    }
                    assert!((rects.last().unwrap().right() - available).abs() < 0.5);
                }
            }
        }
    }

    #[test]
    fn server_tab_order_handles_both_directions_and_no_op_drops() {
        let keys = || {
            vec![
                "a".to_string(),
                "b".to_string(),
                "c".to_string(),
                "d".to_string(),
            ]
        };
        let mut order = keys();
        assert!(move_server_tab(&mut order, "a", "d", true));
        assert_eq!(order, vec!["b", "c", "d", "a"]);
        assert!(move_server_tab(&mut order, "a", "b", false));
        assert_eq!(order, keys());
        assert!(move_server_tab(&mut order, "d", "b", true));
        assert_eq!(order, vec!["a", "b", "d", "c"]);
        let unchanged = order.clone();
        assert!(!move_server_tab(&mut order, "b", "d", false));
        assert!(!move_server_tab(&mut order, "b", "a", true));
        assert!(!move_server_tab(&mut order, "b", "b", true));
        assert!(!move_server_tab(&mut order, "missing", "a", false));
        assert!(!move_server_tab(&mut order, "a", "missing", false));
        assert_eq!(order, unchanged);
    }

    #[test]
    fn saved_tab_order_removes_stale_duplicates_and_appends_new_servers() {
        let mut order = vec!["b".to_string(), "deleted".to_string(), "b".to_string()];
        let keys = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        sync_server_tab_order(&mut order, &keys);
        assert_eq!(order, vec!["b", "a", "c"]);
        sync_server_tab_order(&mut order, &keys);
        assert_eq!(order, vec!["b", "a", "c"]);
        sync_server_tab_order(&mut order, &[]);
        assert!(order.is_empty());
    }

    #[test]
    fn tab_order_is_backward_compatible_and_round_trips() {
        let mut config: ConfigFile = serde_json::from_str(r#"{"servers":[]}"#).unwrap();
        assert!(config.server_tab_order.is_empty());
        config.server_tab_order = vec!["b".into(), "a".into()];
        let loaded: ConfigFile =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(loaded.server_tab_order, vec!["b", "a"]);
        assert!(loaded.servers.is_empty());
    }

    #[test]
    fn compact_server_name_aligns_left_with_a_full_selection_target() {
        let ctx = Context::default();
        let palette = crate::theme::ThemeMode::Dark.palette();
        let mut title_rect = egui::Rect::NOTHING;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 150.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    title_rect =
                        render_server_card_title(ui, "Portfolio", 200.0, 24.0, false, &palette)
                            .rect;
                });
            },
        );
        let text_x = output
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    if text.galley.job.text == "Portfolio" {
                        return Some(text.pos.x);
                    }
                }
                None
            })
            .expect("Server name should be painted");
        assert!((text_x - title_rect.left()).abs() < 1.0);
        assert_eq!(title_rect.width(), 200.0);
    }

    #[test]
    fn sidebar_content_starts_below_tabs_without_moving_right() {
        let ctx = Context::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_width(WORKSPACE_SIDEBAR_WIDTH);
                        ui.set_height(400.0);
                        let parent = ui.max_rect();
                        let mut body = workspace_sidebar_body(ui, true);
                        let first = body.label("Group filter").rect;
                        let second = body.label("Server list").rect;
                        assert_eq!(first.left(), parent.left());
                        assert!(first.top() >= parent.top() + WORKSPACE_HEADER_HEIGHT);
                        assert!(second.top() >= first.bottom());
                        assert!(body.clip_rect().top() >= parent.top() + WORKSPACE_HEADER_HEIGHT);
                    });
                });
            },
        );
    }

    #[test]
    fn sensor_cards_wrap_without_leaving_the_content_column() {
        for (width, expected_rows) in [(340.0, 4), (740.0, 2), (840.0, 1), (1000.0, 1)] {
            let ctx = Context::default();
            let mut cards = Vec::new();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 800.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(Frame::none())
                        .show(ctx, |ui| {
                            sensor_card_columns(ui, 4, |ui, index| {
                                cards.push(
                                    ui.allocate_exact_size(
                                        egui::vec2(
                                            ui.available_width(),
                                            60.0 + index as f32 * 20.0,
                                        ),
                                        egui::Sense::hover(),
                                    )
                                    .0,
                                );
                            });
                        });
                },
            );
            assert_eq!(cards.len(), 4);
            if expected_rows < 4 {
                assert_eq!(cards[0].top(), cards[1].top());
            }
            let mut rows: Vec<_> = cards.iter().map(|r| r.top()).collect();
            rows.dedup();
            assert_eq!(rows.len(), expected_rows);
            for card in cards {
                assert!(card.left() >= 0.0 && card.right() <= width + 1.0);
            }
        }
    }
}
