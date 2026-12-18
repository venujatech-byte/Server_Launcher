include!("ssh_host/general.rs");
include!("ssh_host/ssh.rs");
include!("ssh_host/rdp.rs");
include!("ssh_host/vnc.rs");

pub fn render_ssh_host_modal(
    ctx: &Context,
    state: &mut SshHostModalState,
    palette: &ThemePalette,
    timeout_seconds: u32,
    desktop_defaults: &crate::config::RemoteDesktopSettings,
    config_path: &std::path::Path,
    legacy: bool,
) -> ModalAction {
    if !state.open
        && (state.server_detection.action_running() || state.server_detection.dialog_open())
    {
        state.open = true;
    }
    if !state.open {
        state.pending_test = None;
        state.clear_desktop_passwords();
        return ModalAction::None;
    }

    // Desktop probes and credential staging can start inside the modal,
    // before the encrypted writer can reject an unsuitable candidate.
    if !legacy && (state.pending_save.is_some()
        || !state.password.is_empty()
        || !state.rdp_password.value.is_empty()
        || !state.vnc_password.value.is_empty()
        || matches!(state.tab, RemotePcTab::Rdp | RemotePcTab::Vnc))
    {
        *state = Default::default();
        return ModalAction::NotifyError("Protected desktop and password editing is unavailable in this dialog. Open a saved connection from the machine list.".into());
    }

    if ctx.input(|i| i.key_pressed(Key::Escape))
        && !state.server_detection.action_running()
        && !state.server_detection.dialog_open()
    {
        state.open = false;
        state.pending_test = None;
        state.clear_desktop_passwords();
        return ModalAction::None;
    }

    if let Some(receiver) = &state.pending_test {
        use std::sync::mpsc::TryRecvError;
        state.test_result = match receiver.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Disconnected) => {
                Some(Err("SSH connection test ended unexpectedly.".into()))
            }
            Err(TryRecvError::Empty) => None,
        };
        if state.test_result.is_some() {
            state.pending_test = None;
        }
    }
    if let Some(receiver) = &state.pending_save {
        use std::sync::mpsc::TryRecvError;
        match receiver.try_recv() {
            Ok(Ok((host, staged))) => {
                state.open = state.is_edit;
                state.pending_save = None;
                return ModalAction::SaveSshHost(host, state.editing_id.clone(), staged);
            }
            Ok(Err(error)) => {
                state.pending_save = None;
                return ModalAction::NotifyError(format!("Save failed: {error}"));
            }
            Err(TryRecvError::Disconnected) => {
                state.pending_save = None;
                return ModalAction::NotifyError("The save operation ended unexpectedly.".into());
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    let saving = state.pending_save.is_some();
    let testing = state.pending_test.is_some();
    let parent_locked =
        state.server_detection.action_running() || state.server_detection.dialog_open();

    let mut action = ModalAction::None;
    let mut validation_error = None;
    let title = if state.is_edit {
        "Edit Remote PC"
    } else {
        "Add Remote PC"
    };

    let screen = ctx.screen_rect();
    let side_margin = kit::DIALOG_MARGIN;
    let modal_w = 470.0_f32.min((screen.width() - 2.0 * side_margin - 24.0).max(160.0));
    let max_h = 440.0_f32.min((screen.height() - 60.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;

    let dialog_id = egui::Id::new("add_edit_ssh_host_modal_window");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(14.0).strong())
        .id(dialog_id)
        .order(if parent_locked {
            egui::Order::Middle
        } else {
            egui::Order::Foreground
        })
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .min_width(modal_w)
        .max_width(modal_w)
        .min_height(max_h)
        .max_height(max_h)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_size(egui::vec2(modal_w, max_h))
        .frame(kit::dialog_frame(palette))
        .show(ctx, |ui| {
            kit::apply_dialog_style(ui, palette);
            let column_width = modal_w;
            ui.set_width(column_width);
            ui.set_min_width(column_width);
            ui.set_max_width(column_width);

            let total_height = ui.available_height();
            let tab_height = 36.0;
            let footer_height = 58.0;
            let content_height = (total_height - tab_height - footer_height).max(80.0);

            ui.vertical(|ui| {
                ui.add_space(4.0);

                // Pinned segmented tab row.
                kit::segmented_track(palette)
                    .show(ui, |ui| {
                        ui.set_width(column_width - 8.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let tab_width = ((ui.available_width() - 12.0) / 4.0).max(0.0);
                            let detection_host = state.remote_detection_host();
                            for (tab, label) in [
                                (RemotePcTab::General, "General"),
                                (RemotePcTab::Ssh, "SSH"),
                                (RemotePcTab::Rdp, "RDP"),
                                (RemotePcTab::Vnc, "VNC"),
                            ] {
                                let active = state.tab == tab;
                                if !legacy && matches!(tab, RemotePcTab::Rdp | RemotePcTab::Vnc) {
                                    ui.add_enabled_ui(false, |ui| {
                                        kit::segmented_tab(ui, palette, tab_width, label, 0, false)
                                    }).response.on_disabled_hover_text("Desktop settings are unavailable in protected profiles.");
                                    continue;
                                }
                                let response = kit::segmented_tab(ui, palette, tab_width, label, 0, active);
                                if response.clicked() {
                                    state.tab = tab;
                                    state.scroll_to_top = true;
                                    ctx.request_repaint();
                                }
                                let protocol = match tab {
                                    RemotePcTab::Rdp => Some(
                                        crate::remote_desktop::credentials::DesktopProtocol::Rdp,
                                    ),
                                    RemotePcTab::Vnc => Some(
                                        crate::remote_desktop::credentials::DesktopProtocol::Vnc,
                                    ),
                                    _ => None,
                                };
                                if let Some(indicator) = protocol.and_then(|protocol| {
                                    state.server_detection.indicator(&detection_host, protocol)
                                }) {
                                    let color = match indicator {
                                        "●" => palette.success,
                                        "◐" => palette.warning,
                                        "!" => palette.danger,
                                        _ => palette.text_muted,
                                    };
                                    ui.painter().circle_filled(
                                        response.rect.right_top()
                                            + egui::vec2(-8.0, 6.0),
                                        3.0,
                                        color,
                                    );
                                }
                            }
                        });
                    });

                ui.add_space(8.0);

                // Pinned content viewport: the only scrolling region.
                let viewport_rect = egui::Rect::from_min_size(
                    egui::pos2(ui.cursor().left() - side_margin, ui.cursor().top()),
                    egui::vec2(column_width + 2.0 * side_margin, content_height),
                );
                let content_clip = ui.clip_rect();
                ui.set_clip_rect(content_clip.expand2(egui::vec2(side_margin, 0.0)));
                let mut scroll_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(viewport_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                scroll_ui.set_clip_rect(ui.clip_rect().intersect(viewport_rect));
                let content_width = column_width;
                let reset_scroll = state.scroll_to_top;
                state.scroll_to_top = false;
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("edit_remote_pc_content")
                    .scroll(egui::Vec2b::new(false, true))
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                    )
                    .auto_shrink([false, false])
                    .max_height(content_height)
                    .min_scrolled_height(content_height);
                if reset_scroll {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                let output = scroll.show(&mut scroll_ui, |ui| {
                            ui.set_width(column_width + 2.0 * side_margin);
                            ui.set_min_width(column_width + 2.0 * side_margin);
                            ui.set_max_width(column_width + 2.0 * side_margin);
                            ui.horizontal(|ui| {
                                ui.add_space(side_margin);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(content_width, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                            ui.set_width(content_width);
                            ui.set_min_width(content_width);
                            ui.set_max_width(content_width);
                            ui.add_space(4.0);
                            if testing || saving || parent_locked {
                                ui.disable();
                            }

                            match state.tab {
                                RemotePcTab::General => render_ssh_host_general_tab(ui, state, palette),
                                RemotePcTab::Ssh => render_ssh_host_ssh_tab(ui, state, palette, ctx, timeout_seconds, testing, saving, legacy),
                                RemotePcTab::Rdp => render_ssh_host_rdp_tab(ui, state, palette, timeout_seconds, desktop_defaults, config_path, &mut action),
                                RemotePcTab::Vnc => render_ssh_host_vnc_tab(ui, state, palette, timeout_seconds, desktop_defaults, config_path, &mut action),
                            }

                            validation_error = if state.name.trim().is_empty()
                                || state.host.trim().is_empty()
                            {
                                Some("General: enter a display name and host address.")
                            } else if state
                                .port_str
                                .trim()
                                .parse::<u16>()
                                .ok()
                                .filter(|port| *port > 0)
                                .is_none()
                            {
                                Some("SSH: enter a port from 1 to 65535.")
                            } else if state.user.trim().is_empty() {
                                Some("SSH: enter a username.")
                            } else if !legacy && state.saved_host.as_ref().is_some_and(|saved| {
                                crate::remote_desktop::credentials::references(saved).next().is_some()
                                    && crate::ssh_credentials::binding(saved) != crate::ssh_credentials::binding(&state.host_for_save())
                            }) {
                                Some("This host has saved logins bound to its address and SSH account. Keep the existing address and account while editing.")
                            } else if state.rdp.as_ref().is_some_and(|profile| {
                                profile.enabled
                                    && (profile.port == 0
                                        || (!profile.same_username_as_ssh
                                            && profile.username.trim().is_empty())
                                        || (profile.resolution
                                            == crate::remote_desktop::profile::Resolution::Fixed
                                            && (!(1..=8192).contains(&profile.width)
                                                || !(1..=8192).contains(&profile.height))))
                            }) {
                                Some("RDP: check the port, username, and fixed resolution.")
                            } else if state.vnc.as_ref().is_some_and(|profile| {
                                profile.enabled
                                    && crate::remote_desktop::editor::vnc_port(
                                        &state.vnc_port_text,
                                        &state.host,
                                    )
                                    .is_none()
                            }) {
                                Some("VNC: enter a valid port or display for this host.")
                            } else {
                                None
                            };

                            if saving {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("Saving credentials…")
                                        .size(12.0)
                                        .color(palette.text_muted),
                                );
                            }
                        ui.add_space(20.0);
                                    },
                                );
                            });
                        });
                ui.allocate_space(egui::vec2(column_width, content_height));
                kit::paint_overlay_scrollbar(ui, palette, &output);
                ui.set_clip_rect(content_clip);

                ui.add_space(2.0);

                // Pinned footer: unchanged button styles, minus the SSH test controls.
                ui.vertical(|ui| {
                    if let Some(error) = validation_error {
                        ui.label(RichText::new(error).size(12.0).color(palette.danger));
                    } else if let Some(error) = state.server_detection.desktop_sign_in_error() {
                        ui.label(RichText::new(error).small().color(palette.warning));
                    } else {
                        ui.allocate_space(egui::vec2(ui.available_width(), 14.0));
                    }
                    ui.horizontal(|ui| {
                    if state.is_edit {
                        if let Some(id_to_del) = state.editing_id.clone() {
                            let del_btn = egui::Button::new(
                                RichText::new("Delete Host").size(11.5).color(palette.danger),
                            )
                            .fill(palette.danger_subtle);
                            let delete_response =
                                ui.add_enabled(!saving && !parent_locked, del_btn);
                            kit::focus_ring(ui, palette, &delete_response, delete_response.rect, 10.0);
                            if delete_response.clicked() {
                                action = ModalAction::DeleteSshHost(id_to_del);
                                state.open = false;
                            }
                            let desktop = match state.tab {
                                RemotePcTab::Rdp => Some((crate::remote_desktop::credentials::DesktopProtocol::Rdp, "Open RDP")),
                                RemotePcTab::Vnc => Some((crate::remote_desktop::credentials::DesktopProtocol::Vnc, "Open VNC")),
                                _ => None,
                            };
                            if let Some((protocol, label)) = desktop {
                                ui.add_enabled_ui(!saving && !parent_locked, |ui| {
                                    if kit::secondary_button(ui, label, palette)
                                        .on_hover_text("Open the saved connection profile")
                                        .clicked()
                                    {
                                        action = state.open_saved_desktop(protocol, None);
                                    }
                                });
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let save_btn = egui::Button::new(
                            RichText::new("Save Host")
                                .size(12.0)
                                .strong()
                                .color(palette.accent_text),
                        )
                        .fill(palette.accent)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(95.0, 28.0));

                        let mut host_obj = state.host_for_save();
                        let save_response = ui.add_enabled(
                            !testing && !saving && !parent_locked && validation_error.is_none()
                                && state.has_changes(&host_obj),
                            save_btn,
                        );
                        kit::focus_ring(ui, palette, &save_response, save_response.rect, 8.0);
                        if save_response.clicked() {
                            if state.editing_id.is_none() {
                                host_obj.id = format!("ssh_{}", uuid_short());
                            }
                            if legacy {
                                host_obj.credential_ref = None;
                            }

                            if state.rdp_password.value.is_empty()
                                && state.vnc_password.value.is_empty()
                            {
                                action = ModalAction::SaveSshHost(
                                    host_obj,
                                    state.editing_id.clone(),
                                    Default::default(),
                                );
                                state.open = state.is_edit;
                                is_open = state.is_edit;
                            } else if legacy {
                                state.save_desktop_passwords(host_obj, ctx);
                            }
                        }

                        let cancel_btn = egui::Button::new(
                            RichText::new("Cancel")
                                .size(12.0)
                                .color(palette.text_secondary),
                        )
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(75.0, 28.0));
                        let cancel_response = ui.add_enabled(!parent_locked, cancel_btn);
                        kit::focus_ring(ui, palette, &cancel_response, cancel_response.rect, 8.0);
                        if cancel_response.clicked() {
                            state.open = false;
                            is_open = false;
                        }
                    });
                    });
                });

                ui.add_space(4.0);
            });
        });

    if parent_locked {
        is_open = true;
        window_open = true;
    }
    if !is_open || !window_open {
        state.open = false;
    }
    if !state.open {
        state.pending_test = None;
        state.clear_desktop_passwords();
    }
    action
}
