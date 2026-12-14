use crate::remote_desktop::profile::DEFAULT_VNC_PORT;
use crate::commands::CommandModalState;
use crate::config::{
    CustomAction, CustomLink, CustomScript, SavedCommand, ServerConfig, SshRemoteHost,
};
use crate::remote_desktop::ui_kit as kit;
use crate::scripts::ScriptModalState;
use crate::systemd::NewServiceDefinition;
use crate::theme::CompactTooltip as _;
use crate::theme::ThemePalette;
use egui::{Color32, Context, Key, RichText, Rounding, Stroke, Window};
use std::collections::HashMap;

include!("../../shared/modals/server_templates.rs");

include!("../../shared/modals/server_state.rs");

include!("../../shared/modals/chrome.rs");

include!("../../shared/modals/server_editor.rs");

include!("../../shared/modals/server_fields.rs");

pub fn render_command_palette(
    ctx: &Context,
    state: &mut CommandPaletteState,
    items: &[(String, PaletteAction)],
    palette: &ThemePalette,
) -> ModalAction {
    if !state.open {
        return ModalAction::None;
    }

    let mut action = ModalAction::None;

    // Filter items
    let q = state.query.to_lowercase();
    let tokens: Vec<&str> = q.split_whitespace().collect();
    let filtered: Vec<_> = items
        .iter()
        .filter(|(label, _)| {
            let l_lower = label.to_lowercase();
            tokens.iter().all(|tok| l_lower.contains(tok))
        })
        .collect();

    state.selected_idx = state.selected_idx.min(filtered.len().saturating_sub(1));

    // Key navigation
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.open = false;
        return ModalAction::None;
    }

    if ctx.input(|i| i.key_pressed(Key::ArrowDown)) && !filtered.is_empty() {
        state.selected_idx = (state.selected_idx + 1) % filtered.len();
    }
    if ctx.input(|i| i.key_pressed(Key::ArrowUp)) && !filtered.is_empty() {
        state.selected_idx = if state.selected_idx == 0 {
            filtered.len() - 1
        } else {
            state.selected_idx - 1
        };
    }

    if ctx.input(|i| i.key_pressed(Key::Enter)) && !filtered.is_empty() {
        let idx = state.selected_idx.min(filtered.len() - 1);
        action = ModalAction::ExecutePaletteAction(filtered[idx].1.clone());
        state.open = false;
        return action;
    }

    let screen = ctx.screen_rect();
    let modal_w = 540.0_f32.min(screen.width() - 40.0).max(360.0);
    let max_h = (screen.height() - 100.0).max(300.0);

    let mut is_open = state.open;
    let dialog_id = egui::Id::new("quick_launch_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new("Quick Launch")
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .title_bar(false)
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .min_width(modal_w)
        .max_width(modal_w)
        .anchor(egui::Align2::CENTER_TOP, [0.0, 70.0])
        .default_height(400.0)
        .max_height(max_h)
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .rounding(14.0)
                .inner_margin(14.0)
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                }),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.visuals_mut().extreme_bg_color = palette.bg_input;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} Quick Launch", crate::lucide::ZAP))
                        .size(14.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new(crate::lucide::X)
                                .size(12.0)
                                .color(palette.text_secondary),
                        )
                        .clicked()
                    {
                        state.open = false;
                    }
                    ui.label(
                        RichText::new("Esc to close")
                            .size(10.5)
                            .color(palette.text_muted),
                    );
                });
            });

            ui.add_space(8.0);

            let res = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .hint_text(
                        RichText::new("Search servers, actions, groups, or links…")
                            .color(palette.text_muted),
                    )
                    .font(egui::FontId::proportional(12.0))
                    .margin(egui::vec2(8.0, 6.0))
                    .desired_width(f32::INFINITY),
            );
            res.request_focus();

            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height(280.0)
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.add_space(10.0);
                        ui.label(RichText::new("No matching actions").weak());
                    } else {
                        for (i, (label, act)) in filtered.iter().enumerate() {
                            let selected = i == state.selected_idx;
                            let text = RichText::new(label).size(12.0).color(if selected {
                                palette.accent_text
                            } else {
                                palette.text_secondary
                            });
                            let row = egui::Button::new(text)
                                .fill(if selected {
                                    palette.accent
                                } else {
                                    palette.bg_card
                                })
                                .stroke(Stroke::NONE)
                                .rounding(8.0)
                                .wrap_mode(egui::TextWrapMode::Truncate);
                            let width = ui.available_width();
                            let resp = ui
                                .with_layout(
                                    egui::Layout::top_down_justified(egui::Align::Min),
                                    |ui| ui.add_sized([width, 27.0], row),
                                )
                                .inner
                                .hover_tip(label);
                            if selected
                                && ui.input(|i| {
                                    i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)
                                })
                            {
                                resp.scroll_to_me(None);
                            }
                            if resp.clicked() {
                                action = ModalAction::ExecutePaletteAction((*act).clone());
                                state.open = false;
                            }
                        }
                    }
                });

            ui.add_space(8.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Type to filter • Up/Down navigate • Enter select")
                        .size(10.0)
                        .color(palette.text_muted),
                );
            });
        });

    if !is_open {
        state.open = false;
    }
    action
}

include!("../../shared/modals/host_state.rs");

include!("../../shared/modals/ssh_host.rs");

include!("../../shared/modals/close_confirmation.rs");

// ═════════════════════════════════════════════════════════════════════════════
// SCRIPT MODAL (Create / Edit Custom Script)
// ═════════════════════════════════════════════════════════════════════════════
pub fn render_script_modal(
    ctx: &Context,
    state: &mut ScriptModalState,
    palette: &ThemePalette,
) -> Option<CustomScript> {
    if !state.open {
        return None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }
    let mut result = None;
    let title = if state.is_edit {
        "Edit script"
    } else {
        "New script"
    };
    let screen = ctx.screen_rect();
    let size = editor_dialog_size(screen);
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("script_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(14.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_size(size)
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.set_width(size.x);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(11.5));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
            ui.label(
                RichText::new("Save a reusable script for this host.")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            ui.add_space(4.0);
            let body_height = (ui.available_height() - 37.0).max(40.0);
            let (_, viewport) = ui.allocate_space(egui::vec2(size.x, body_height));
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("script_form")
                    .max_rect(viewport)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            body.set_clip_rect(ui.clip_rect().intersect(viewport));
            egui::ScrollArea::vertical()
                .id_salt(("script_modal_body", &state.id))
                .max_height(body_height)
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .show(&mut body, |ui| {
                    if let Some(error) = &state.error {
                        ui.label(RichText::new(error).size(11.5).color(palette.danger));
                    }
                    // Script name and interpreter use the same field sizing as the server form.
                    ui.label(RichText::new("Script name *").size(12.0).strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut state.name)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .clip_text(true)
                            .desired_width(ui.available_width())
                            .hint_text(
                                RichText::new("e.g. Health check or database backup")
                                    .color(palette.text_muted),
                            ),
                    );
                    ui.add_space(4.0);
                    // Shell / interpreter selection preserves the saved interpreter when editing.
                    ui.horizontal(|ui| {
                        ui.set_min_height(30.0);
                        ui.label(RichText::new("Interpreter").size(12.0).strong());
                        egui::ComboBox::from_id_salt("script_shell_combo")
                            .selected_text(
                                RichText::new(&state.shell).color(palette.text_secondary),
                            )
                            .width(160.0_f32.min(ui.available_width().max(0.0)))
                            .show_ui(ui, |ui| {
                                if cfg!(windows) && state.host_id.is_none() {
                                    for shell in ["powershell.exe", "pwsh", "cmd.exe", "python"] {
                                        ui.selectable_value(
                                            &mut state.shell,
                                            shell.to_string(),
                                            shell,
                                        );
                                    }
                                }
                                for shell in ["bash", "sh", "python3", "zsh"] {
                                    ui.selectable_value(&mut state.shell, shell.to_string(), shell);
                                }
                            });
                    });
                    ui.add_space(4.0);
                    // The directory gets a full row so long paths cannot displace Browse.
                    ui.label(RichText::new("Working directory").size(12.0).strong());
                    ui.horizontal(|ui| {
                        let width =
                            (ui.available_width() - 76.0 - ui.spacing().item_spacing.x).max(0.0);
                        ui.add_sized(
                            [width, 30.0],
                            egui::TextEdit::singleline(&mut state.cwd)
                                .text_color(palette.text_secondary)
                                .font(egui::TextStyle::Monospace)
                                .margin(egui::vec2(8.0, 6.0))
                                .min_size(egui::vec2(0.0, 30.0))
                                .clip_text(true)
                                .hint_text(
                                    RichText::new("Optional · current directory")
                                        .color(palette.text_muted),
                                ),
                        );
                        let browse = egui::Button::new(
                            RichText::new("Browse…")
                                .size(11.5)
                                .color(palette.text_secondary),
                        )
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0));
                        if ui.add_sized([76.0, 30.0], browse).clicked() {
                            if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                state.cwd = path.to_string_lossy().into_owned();
                            }
                        }
                    });
                    ui.add_space(4.0);
                    // Startup behaviour stays explicit and separate from the code editor.
                    egui::Frame::none()
                        .fill(palette.bg_subtle)
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.checkbox(
                                &mut state.autostart,
                                RichText::new("Run automatically")
                                    .size(11.5)
                                    .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new(
                                    "Run when the launcher opens or connects to this host.",
                                )
                                .size(10.5)
                                .color(palette.text_muted),
                            );
                        });
                    ui.add_space(4.0);
                    ui.label(RichText::new("Script content *").size(12.0).strong());
                    let editor_height = (body_height - 245.0).clamp(90.0, 180.0);
                    egui::Frame::none()
                        .fill(palette.terminal_bg)
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(("script_modal_editor", &state.id))
                                .min_scrolled_height(editor_height)
                                .max_height(editor_height)
                                .auto_shrink([false, false])
                                .drag_to_scroll(false)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut state.script_body)
                                            .code_editor()
                                            .text_color(palette.text_secondary)
                                            .frame(false)
                                            .hint_text(
                                                RichText::new("Enter your script…")
                                                    .color(palette.text_muted),
                                            )
                                            .desired_rows(1)
                                            .desired_width(ui.available_width())
                                            .min_size(egui::vec2(0.0, editor_height)),
                                    );
                                });
                        });
                });
            ui.add_space(4.0);
            // Save and Cancel stay outside the scrolling form.
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save = egui::Button::new(
                        RichText::new(format!("{} Save script", crate::lucide::SAVE))
                            .size(11.5)
                            .color(palette.accent_text),
                    )
                    .fill(palette.accent)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(104.0, 30.0));
                    if ui.add(save).clicked() {
                        if state.name.trim().is_empty() {
                            state.error = Some("Script name cannot be empty".to_string());
                        } else if state.script_body.trim().is_empty() {
                            state.error = Some("Script body cannot be empty".to_string());
                        } else {
                            result = Some(CustomScript {
                                id: state.id.clone(),
                                name: state.name.trim().to_string(),
                                script: state.script_body.clone(),
                                shell: state.shell.trim().to_string(),
                                cwd: state.cwd.trim().to_string(),
                                autostart: state.autostart,
                                host_id: state.host_id.clone(),
                            });
                            state.open = false;
                            is_open = false;
                        }
                    }
                    let cancel = egui::Button::new(
                        RichText::new("Cancel")
                            .size(11.5)
                            .color(palette.text_secondary),
                    )
                    .fill(palette.bg_button)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(76.0, 30.0));
                    if ui.add(cancel).clicked() {
                        is_open = false;
                    }
                });
            });
        });
    if !window_open || !is_open {
        state.open = false;
    }
    result
}

include!("../../shared/modals/command_service.rs");

pub fn render_remote_start_server_modal(
    ctx: &Context,
    state: &mut RemoteStartServerModalState,
    palette: &ThemePalette,
) -> Option<RemoteStartServerRequest> {
    if !state.open {
        return None;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }

    let mut result = None;
    let title = "Start Remote Server";
    let screen = ctx.screen_rect();
    let modal_w = 560.0_f32.min((screen.width() - 48.0).max(200.0));
    let max_h = 640.0_f32.min((screen.height() - 60.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("remote_start_server_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(17.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w)
        .max_width(modal_w)
        .max_height(max_h)
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::same(18.0)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(11.5));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
            ui.visuals_mut().widgets.inactive.bg_fill = palette.bg_button;
            ui.visuals_mut().widgets.hovered.weak_bg_fill = palette.bg_card_active;
            ui.visuals_mut().widgets.active.weak_bg_fill = palette.accent_subtle;
            ui.add_space(4.0);

            egui::ScrollArea::vertical()
                .id_salt("remote_start_form")
                .max_height((max_h - 100.0).max(80.0))
                .show(ui, |ui| {
                    // Subtitle: Target host info
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Target Host:")
                                .size(11.0)
                                .color(palette.text_muted),
                        );
                        egui::Frame::none()
                            .fill(palette.accent_subtle)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(&state.host_name)
                                        .size(11.0)
                                        .strong()
                                        .color(palette.accent),
                                );
                            });
                    });
                    ui.add_space(4.0);

                    if let Some(ref err) = state.error {
                        egui::Frame::none()
                            .fill(palette.danger_subtle)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        crate::lucide::ALERT_TRIANGLE,
                                        err
                                    ))
                                    .size(11.0)
                                    .color(palette.danger),
                                );
                            });
                        ui.add_space(4.0);
                    }

                    // Server Name
                    ui.label(
                        RichText::new("Server / Service Name:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.name)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. web-app, node-backend, nginx")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Port (optional)
                    ui.label(
                        RichText::new("Port (optional):")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.port)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(RichText::new("e.g. 8080 or 3000").color(palette.text_muted))
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Command
                    ui.label(
                        RichText::new("Launch Command:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.command)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. python3 -m http.server 8080 or npm run dev")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Working directory
                    ui.label(
                        RichText::new("Working Directory:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.cwd)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. /var/www or ~/projects/app")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(14.0);
                });
            // Buttons
            ui.horizontal(|ui| {
                let btn_cancel = egui::Button::new(
                    RichText::new("Cancel")
                        .size(12.0)
                        .color(palette.text_secondary),
                )
                .fill(palette.bg_button)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(8.0))
                .min_size(egui::vec2(75.0, 28.0));
                if ui.add(btn_cancel).clicked() {
                    state.open = false;
                    is_open = false;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_start = egui::Button::new(
                        RichText::new(format!("{} Start Server", crate::lucide::PLAY))
                            .size(12.0)
                            .strong()
                            .color(palette.accent_text),
                    )
                    .fill(palette.accent)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(120.0, 28.0));

                    if ui.add(btn_start).clicked() {
                        let cmd_trimmed = state.command.trim();
                        if cmd_trimmed.is_empty() {
                            state.error = Some("Launch Command cannot be empty".to_string());
                        } else {
                            let name = if state.name.trim().is_empty() {
                                if let Ok(p) = state.port.trim().parse::<u16>() {
                                    format!("port_{}", p)
                                } else {
                                    cmd_trimmed
                                        .split_whitespace()
                                        .next()
                                        .unwrap_or("remote_server")
                                        .to_string()
                                }
                            } else {
                                state.name.trim().to_string()
                            };

                            let parsed_port = state.port.trim().parse::<u16>().ok();

                            result = Some(RemoteStartServerRequest {
                                host_id: state.host_id.clone(),
                                name,
                                port: parsed_port,
                                command: cmd_trimmed.to_string(),
                                cwd: state.cwd.trim().to_string(),
                            });
                            state.open = false;
                            is_open = false;
                        }
                    }
                });
            });
        });

    if !is_open || !window_open {
        state.open = false;
    }

    result
}

include!("../../shared/modals/sudo.rs");

include!("../../shared/modals/power.rs");

include!("../../shared/modals/tests.rs");
