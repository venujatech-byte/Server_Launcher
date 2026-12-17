impl LauncherApp {
    fn show_local_workspace(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        // ═════════════════════════════════════════════════════════════════
        // LOCAL PC VIEW: Left Sidebar + Right Main Area (Remaining)
        // ═════════════════════════════════════════════════════════════════
        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(p.bg_main)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin {
                        left: 0.0,
                        right: 16.0,
                        top: 4.0,
                        bottom: 6.0,
                    }),
            )
            .show(ctx, |ui| {
                if self.active_sidebar_tab == SidebarTab::Apps {
                    let p = self.palette();
                    crate::apps::ui::render_apps_page(&mut self.apps_manager, ui, &p, None);
                    return;
                }
                let header_rect = ui.available_rect_before_wrap();
                let total_h = ui.available_height().max(0.0);
                let left_w = self.workspace_sidebar_width();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.set_height(total_h);
                    ui.set_min_height(total_h);

                    // LEFT SIDEBAR
                    Frame::none()
                        .fill(if self.active_sidebar_tab == SidebarTab::Servers { p.bg_main } else { p.bg_sidebar })
                        .stroke(Stroke::NONE)
                        .inner_margin(WORKSPACE_SIDEBAR_MARGIN)
                        .show(ui, |ui| {
                            ui.set_width(left_w);
                            ui.set_min_width(left_w);
                            ui.set_max_width(left_w);
                            ui.set_height(total_h);
                            ui.set_min_height(total_h);
                            ui.spacing_mut().item_spacing.x = ui.ctx().style().spacing.item_spacing.x;
                            let mut body_ui = workspace_sidebar_body(ui, false);
                            self.render_left_panel(&mut body_ui);
                        });

                    ui.add_space(WORKSPACE_GAP);

                    // RIGHT MAIN AREA: Fills 100% of remaining width
                    let right_w = ui.available_width().max(0.0);
                    ui.allocate_ui_with_layout(egui::vec2(right_w, total_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.x = ui.ctx().style().spacing.item_spacing.x;
                        ui.set_width(right_w);
                        ui.set_max_width(right_w);
                        ui.set_height(total_h);
                        ui.set_min_height(total_h);
                        if self.active_sidebar_tab == SidebarTab::Sensors {
                            ui.add_space(WORKSPACE_HEADER_HEIGHT);
                        }
                        self.render_right_panel(ui);
                    });
                });
                self.render_workspace_header(ui, header_rect, None);
            });
    }
}
