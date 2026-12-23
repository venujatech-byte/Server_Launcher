#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_desktop_tabs_display_service_scan() {
        for render in [render_ssh_host_rdp_tab, render_ssh_host_vnc_tab] {
            let ctx = egui::Context::default();
            let mut state = SshHostModalState::default();
            state.host = "example.invalid".into();
            state.user = "fixture".into();
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render(
                        ui, &mut state, &crate::theme::ThemeMode::Dark.palette(), 10,
                        &Default::default(), std::path::Path::new("fixture"), false,
                        &mut ModalAction::None,
                    );
                });
            });
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Scan")
            }));
        }
    }

    #[test]
    fn test_apply_json_snippet_user_mcp_format() {
        let mut modal = AddEditModalState::default();
        let snippet = r#"{
  "servers": {
    "stitch": {
      "type": "http",
      "url": "https://stitch.googleapis.com/mcp",
      "headers": {
        "X-Goog-Api-Key": "YOUR_API_KEY"
      }
    }
  }
}"#;
        let res = modal.apply_json_snippet(snippet);
        assert!(res.is_ok(), "apply_json_snippet should succeed");
        assert_eq!(modal.key, "stitch");
        assert_eq!(modal.name, "Stitch");
        assert_eq!(modal.server_type, "http");
        assert_eq!(modal.url, "https://stitch.googleapis.com/mcp");
        assert_eq!(modal.group, "MCP");
        assert_eq!(modal.headers.len(), 1);
        assert_eq!(modal.headers[0].0, "X-Goog-Api-Key");
        assert_eq!(modal.headers[0].1, "YOUR_API_KEY");
        assert!(modal.command.contains("curl -i"));
        assert!(modal.command.contains("X-Goog-Api-Key"));

        let cfg = modal
            .to_server_config()
            .expect("Should convert to ServerConfig");
        assert_eq!(cfg.key, "stitch");
        assert_eq!(cfg.server_type.as_deref(), Some("http"));
        assert_eq!(
            cfg.url.as_deref(),
            Some("https://stitch.googleapis.com/mcp")
        );
        assert_eq!(cfg.group, "MCP");
    }

    #[test]
    fn editing_remote_pc_requires_a_change_to_save() {
        let host = serde_json::from_str(r#"{"id":"test","host":"example.test","name":"Test","vnc":{"enabled":true,"port":5900}}"#).unwrap();
        let mut state = SshHostModalState::default();
        state.open_edit(&host);
        assert!(!state.has_changes(&state.host_for_save()));

        state.vnc_port_text = "5901".into();
        assert!(state.has_changes(&state.host_for_save()));
        state.vnc_port_text = "5900".into();
        assert!(!state.has_changes(&state.host_for_save()));

        state.name = "Renamed".into();
        let saved = state.host_for_save();
        state.refresh_saved_profiles(&saved);
        assert!(!state.has_changes(&state.host_for_save()));

        state.rdp_password.value.push_str("changed");
        assert!(state.has_changes(&state.host_for_save()));
        state.clear_desktop_passwords();
        assert!(!state.has_changes(&state.host_for_save()));
    }

    #[test]
    fn test_sudo_modal_state() {
        let mut modal = SudoModalState::default();
        let script = CustomScript {
            id: "s1".to_string(),
            name: "Test Sudo".to_string(),
            script: "sudo apt update".to_string(),
            shell: "bash".to_string(),
            cwd: "".to_string(),
            autostart: false,
            host_id: None,
        };

        modal.open_for_script(script.clone(), None);
        assert!(modal.open);
        assert_eq!(
            modal.script.as_ref().map(|s| s.name.as_str()),
            Some("Test Sudo")
        );
        assert_eq!(modal.host_id, None);
        assert!(modal.password.is_empty());
        assert!(modal.auto_focus_requested);

        modal.close();
        assert!(!modal.open);
        assert!(modal.script.is_none());
    }

    #[test]
    fn reopening_ssh_host_modal_discards_previous_probe() {
        let mut modal = SshHostModalState::default();
        modal.open_add();
        let (sender, receiver) = std::sync::mpsc::channel();
        modal.pending_test = Some(receiver);

        modal.open_add();

        assert!(sender
            .send(Ok("Connected to previous host".into()))
            .is_err());
        assert!(modal.test_result.is_none());
    }

    #[test]
    fn test_remote_reboot_modal_state() {
        let mut modal = RemoteRebootModalState::default();
        let host = SshRemoteHost {
            id: "host-1".to_string(),
            name: "My Server".to_string(),
            user: "root".to_string(),
            host: "192.168.1.100".to_string(),
            port: 22,
            key_path: "".to_string(),
            password: "saved_pass".to_string(),
            credential_ref: None,
            remote_cwd: "".to_string(),
            use_agent: true,
            strict_host_key: false,
            rdp: None,
            vnc: None,
        };
        modal.open_for_host(&host);
        assert!(modal.open);
        assert_eq!(
            modal.host.as_ref().map(|h| h.name.as_str()),
            Some("My Server")
        );
        assert_eq!(modal.password, "saved_pass");
        assert!(modal.auto_focus_requested);

        modal.close();
        assert!(!modal.open);
        assert!(modal.host.is_none());
        assert!(modal.password.is_empty());
    }

    #[test]
    fn test_remote_shutdown_modal_state() {
        let mut modal = RemoteShutdownModalState::default();
        let host = SshRemoteHost {
            id: "host-1".to_string(),
            name: "My Server".to_string(),
            user: "admin".to_string(),
            host: "192.168.1.50".to_string(),
            port: 22,
            key_path: "".to_string(),
            password: "saved_pass".to_string(),
            credential_ref: None,
            remote_cwd: "".to_string(),
            use_agent: true,
            strict_host_key: false,
            rdp: None,
            vnc: None,
        };
        modal.open_for_host(&host);
        assert!(modal.open);
        assert_eq!(
            modal.host.as_ref().map(|h| h.name.as_str()),
            Some("My Server")
        );
        assert_eq!(modal.password, "saved_pass");
        assert!(modal.auto_focus_requested);

        modal.close();
        assert!(!modal.open);
        assert!(modal.host.is_none());
        assert!(modal.password.is_empty());
    }

    #[test]
    fn test_server_templates_catalog() {
        assert!(
            SERVER_TEMPLATES.len() >= 30,
            "Template catalog should have at least 30 templates, found {}",
            SERVER_TEMPLATES.len()
        );

        let names: Vec<&str> = SERVER_TEMPLATES.iter().map(|t| t.name).collect();
        assert!(
            names.iter().any(|n| n.contains("Firebase")),
            "Catalog must contain Firebase template"
        );
        assert!(
            names.iter().any(|n| n.contains("PostgreSQL")),
            "Catalog must contain PostgreSQL template"
        );
        assert!(
            names.iter().any(|n| n.contains("MySQL")),
            "Catalog must contain MySQL template"
        );
        assert!(
            names.iter().any(|n| n.contains("MariaDB")),
            "Catalog must contain MariaDB template"
        );

        for (idx, tpl) in SERVER_TEMPLATES.iter().enumerate() {
            assert!(
                !tpl.name.trim().is_empty(),
                "Template name cannot be empty at {}",
                idx
            );
            assert!(
                !tpl.command.trim().is_empty(),
                "Template command cannot be empty for {}",
                tpl.name
            );
            assert!(
                !tpl.group.trim().is_empty(),
                "Template group cannot be empty for {}",
                tpl.name
            );

            let mut modal = AddEditModalState::default();
            modal.open_new();
            modal.apply_template(idx + 1);

            assert_eq!(modal.name, tpl.name);
            assert_eq!(modal.command, tpl.command);
            assert_eq!(modal.stop_command, tpl.stop_command);
            assert_eq!(modal.port_str, tpl.port.to_string());
            assert_eq!(modal.group, tpl.group);
            assert!(
                !modal.key.is_empty(),
                "Key must not be empty after template apply: {}",
                tpl.name
            );

            let config_res = modal.to_server_config();
            assert!(
                config_res.is_ok(),
                "Template {} must convert to a valid ServerConfig: {:?}",
                tpl.name,
                config_res.err()
            );
        }
    }

    #[test]
    fn test_server_dialog_render_preserves_configuration() {
        for mode in [
            crate::theme::ThemeMode::Dark,
            crate::theme::ThemeMode::Light,
        ] {
            for size in [egui::vec2(800.0, 700.0), egui::vec2(360.0, 480.0)] {
                let ctx = egui::Context::default();
                let palette = mode.palette();
                ctx.set_visuals(palette.egui_visuals());
                let mut state = AddEditModalState::default();
                state.open_new();
                state.key = "ui_example".into();
                state.name = "Example".into();
                state.command = "npm run dev".into();
                state.port_str = "8080".into();
                state.env_text = "EXAMPLE=value".into();
                state.actions.push(("Build".into(), "npm run build".into()));
                state
                    .links
                    .push(("Local".into(), "http://localhost:8080".into()));
                state.autostart = true;
                state.auto_restart = true;
                state.own_console = true;
                let expected = serde_json::to_value(state.to_server_config().unwrap()).unwrap();
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    assert!(matches!(
                        render_add_edit_modal(ctx, &mut state, &palette),
                        ModalAction::None
                    ));
                });
                assert_eq!(
                    serde_json::to_value(state.to_server_config().unwrap()).unwrap(),
                    expected
                );
                assert!(state.open);
            }
        }
    }

    #[test]
    fn test_modal_input_visuals_light_grey() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut is_open = true;
                render_modal_titlebar(ui, "Test Modal", &mut is_open);
                let visuals = ui.visuals();

                // Input typed text must render in light grey
                let text_color = visuals
                    .override_text_color
                    .expect("override_text_color must be set");
                assert!(
                    text_color.r() >= 200 && text_color.g() >= 200 && text_color.b() >= 200,
                    "Input text color must be light grey, got {:?}",
                    text_color
                );

                // Placeholders (weak_text_color) must also render in light grey
                let weak_color = visuals.weak_text_color();
                assert!(
                    weak_color.r() >= 180 && weak_color.g() >= 180 && weak_color.b() >= 180,
                    "Placeholder text color must be light grey, got {:?}",
                    weak_color
                );

                // Inactive and noninteractive strokes must be light grey
                assert!(visuals.widgets.inactive.fg_stroke.color.r() >= 190);
                assert!(visuals.widgets.noninteractive.fg_stroke.color.r() >= 190);
            });
        });
    }
}
