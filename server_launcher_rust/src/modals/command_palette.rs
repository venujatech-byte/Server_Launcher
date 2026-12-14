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
    let modal_w = 470.0_f32.min(screen.width() - 40.0).max(340.0);
    let modal_h = 350.0_f32.min((screen.height() - 100.0).max(280.0));
    let list_h = (modal_h - 110.0).max(120.0);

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
        .anchor(egui::Align2::CENTER_TOP, [0.0, 70.0])
        .fixed_size(egui::vec2(modal_w, modal_h))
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
                .min_scrolled_height(list_h)
                .max_height(list_h)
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
