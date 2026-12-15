fn render_apps_status_bar(state: &mut AppsManagerState, ui: &mut Ui, p: &ThemePalette, remote: bool) {
    // Reserve the footer inside the list pane so log visibility cannot resize the inspector.
    egui::TopBottomPanel::bottom(ui.id().with("apps_bottom"))
        .show_separator_line(false)
        .frame(Frame::none())
        .show_inside(ui, |ui| {
            if remote {
                ui.label(RichText::new("SSH inventory").size(11.0).color(p.text_muted));
            } else {
                render_task_drawer(state, ui, p);
            }
        });
}

fn render_task_drawer(state: &mut AppsManagerState, ui: &mut Ui, p: &ThemePalette) {
    Frame::none()
    .fill(p.bg_card)
    .rounding(Rounding::same(8.0))
    .inner_margin(egui::Margin::symmetric(12.0, 6.0))
    .show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().button_padding = egui::vec2(8.0, 2.0);
        ui.horizontal(|ui| {
            if state.task_running {
                ui.spinner();
            }
            let left_text = if state.task_running {
                state.task_title.clone()
            } else if state.filter == AppFilter::Repos {
                format!("Showing {} repositories", state.repos.len())
            } else {
                format!(
                    "Showing {} of {} items",
                    state.filtered_indices.len(),
                    state.apps.len()
                )
            };
            ui.label(RichText::new(left_text).size(11.0).color(p.text_secondary));

            if !state.task_running && !state.task_title.is_empty() {
                ui.label(
                    RichText::new(format!("· {} ({} lines)", state.task_title, state.task_logs.len()))
                        .size(11.0)
                        .color(p.text_muted),
                );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let toggle_lbl = if state.log_drawer_open { "Hide Log" } else { "Show Log" };
                if ghost_button(ui, toggle_lbl, p.text_secondary, p, true).clicked() {
                    state.log_drawer_open = !state.log_drawer_open;
                }
                if !state.task_logs.is_empty()
                    && ghost_button(ui, "Clear", p.text_muted, p, true).clicked()
                {
                    state.task_logs.clear();
                }
            });
        });

        if state.log_drawer_open {
            ui.add_space(4.0);
            Frame::none()
                .fill(p.terminal_bg)
                .rounding(Rounding::same(6.0))
                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("apps_task_log_scroll")
                        .max_height(84.0)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if state.task_logs.is_empty() {
                                ui.label(
                                    RichText::new("No task output yet.")
                                        .monospace()
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                            } else {
                                for line in &state.task_logs {
                                    let color = if line.starts_with("[error]") || line.starts_with("[stderr]") {
                                        p.log_stderr
                                    } else if line.starts_with("==>") {
                                        p.accent
                                    } else {
                                        p.log_stdout
                                    };
                                    ui.label(RichText::new(line).monospace().size(11.0).color(color));
                                }
                            }
                        });
                });
        }
            });
}
