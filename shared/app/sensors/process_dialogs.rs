impl LauncherApp {
    pub(in crate::app) fn render_proc_properties_modal(&mut self, ctx: &Context, palette: &crate::theme::ThemePalette) {
        if let Some((pid, res)) = self.proc_details_receiver.lock().unwrap().take() {
            if self.proc_properties_pid == pid {
                self.proc_properties_loading = false;
                match res {
                    Ok(data) => self.proc_properties_data = Some(data),
                    Err(e) => self.proc_properties_error = Some(e),
                }
            }
        }

        if !self.proc_properties_modal_open {
            return;
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.proc_properties_modal_open = false;
            return;
        }

        let mut is_open = self.proc_properties_modal_open;
        let screen = ctx.screen_rect();
        let modal_w = 560.0_f32.min(screen.width() - 40.0).max(380.0);
        let max_h = (screen.height() - 60.0).max(420.0);

        let window_id = egui::Id::new("proc_properties_modal_dialog");
        let drag_offset = ctx.data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset"))).unwrap_or_default();

        egui::Window::new("Process Properties")
            .id(window_id)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .current_pos(screen.center() + drag_offset)
            .pivot(egui::Align2::CENTER_CENTER)
            .min_width(modal_w)
            .max_width(modal_w)
            .default_height(480.0)
            .max_height(max_h)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(17, 19, 27))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                    .rounding(Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 8.0),
                        blur: 24.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(160),
                    })
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0)),
            )
            .show(ctx, |ui| {
                crate::modals::render_modal_titlebar(ui, &format!("Properties: {} (PID {})", self.proc_properties_name, self.proc_properties_pid), &mut is_open);
                ui.add_space(8.0);

                ScrollArea::vertical().max_height((max_h - 100.0).max(100.0)).show(ui, |ui| {
                    if self.proc_properties_loading {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.spinner();
                            ui.add_space(8.0);
                            ui.label(RichText::new("Reading process metadata...").size(12.0).color(palette.text_muted));
                        });
                        ui.add_space(40.0);
                    } else if let Some(ref err) = self.proc_properties_error {
                        ui.add_space(16.0);
                        ui.label(RichText::new(format!("Error: {}", err)).size(12.0).color(palette.danger));
                        ui.add_space(16.0);
                    } else if let Some(ref details) = self.proc_properties_data {
                        // Summary status chips
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                            let (state_color, state_bg) = if details.state.starts_with('R') || details.state == "Running" {
                                (Color32::from_rgb(52, 211, 153), Color32::from_rgba_unmultiplied(16, 185, 129, 30))
                            } else if details.state.starts_with('T') || details.state.contains("stopped") {
                                (Color32::from_rgb(251, 191, 36), Color32::from_rgba_unmultiplied(245, 158, 11, 30))
                            } else {
                                (palette.text_secondary, palette.bg_button)
                            };
                            Frame::none().fill(state_bg).rounding(Rounding::same(999.0)).inner_margin(egui::Margin::symmetric(10.0, 3.5)).show(ui, |ui| {
                                ui.label(RichText::new(&details.state).size(11.0).strong().color(state_color));
                            });

                            Frame::none().fill(palette.bg_button).rounding(Rounding::same(999.0)).inner_margin(egui::Margin::symmetric(10.0, 3.5)).show(ui, |ui| {
                                ui.label(RichText::new(format!("PID {}", details.pid)).size(11.0).color(palette.text_primary));
                            });

                            if !details.user.is_empty() {
                                Frame::none().fill(palette.bg_button).rounding(Rounding::same(999.0)).inner_margin(egui::Margin::symmetric(10.0, 3.5)).show(ui, |ui| {
                                    ui.label(RichText::new(&details.user).size(11.0).color(palette.text_secondary));
                                });
                            }

                            Frame::none().fill(palette.bg_button).rounding(Rounding::same(999.0)).inner_margin(egui::Margin::symmetric(10.0, 3.5)).show(ui, |ui| {
                                ui.label(RichText::new(format!("{} threads", details.threads)).size(11.0).color(palette.text_secondary));
                            });
                        });

                        ui.add_space(10.0);

                        // Key metrics table
                        Frame::none()
                            .fill(Color32::from_rgb(22, 25, 35))
                            .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                            .show(ui, |ui| {
                                egui::Grid::new("proc_props_details_grid")
                                    .num_columns(2)
                                    .spacing(egui::vec2(20.0, 6.0))
                                    .show(ui, |ui| {
                                        let mut prop_row = |name: &str, val: &str| {
                                            ui.label(RichText::new(name).size(11.5).color(palette.text_muted));
                                            ui.label(RichText::new(val).size(11.5).monospace().color(palette.text_primary));
                                            ui.end_row();
                                        };
                                        prop_row("Parent Process (PPID)", &details.ppid.map_or("-".to_string(), |p| p.to_string()));
                                        prop_row("Priority (Nice)", &details.nice.to_string());
                                        prop_row("CPU Usage", &format!("{}%", reported_sensor_value(Some(details.cpu_usage), 1)));
                                        prop_row("Memory (RSS)", &crate::sensors::format_bytes(details.rss_bytes));
                                        if details.vsz_bytes > 0 {
                                            prop_row("Virtual Memory (VSZ)", &crate::sensors::format_bytes(details.vsz_bytes));
                                        }
                                    });
                            });

                        ui.add_space(10.0);

                        // Paths and command line recessed code wells
                        let render_path_well = |ui: &mut egui::Ui, title: &str, content: &str| {
                            if content.is_empty() { return; }
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(title).size(11.0).strong().color(palette.text_secondary));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let btn = egui::Button::new(RichText::new(format!("{} Copy", crate::lucide::COPY)).size(10.0).color(palette.text_muted))
                                        .fill(palette.bg_button)
                                        .rounding(Rounding::same(4.0));
                                    if ui.add(btn).hover_tip("Copy to clipboard").clicked() {
                                        ui.ctx().output_mut(|o| o.copied_text = content.to_string());
                                    }
                                });
                            });
                            ui.add_space(2.0);
                            Frame::none()
                                .fill(Color32::from_rgb(12, 14, 20))
                                .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.3)))
                                .rounding(Rounding::same(6.0))
                                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                .show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(content)
                                                .size(10.5)
                                                .monospace()
                                                .color(palette.text_primary),
                                        )
                                        .wrap(),
                                    );
                                });
                            ui.add_space(6.0);
                        };

                        render_path_well(ui, "Command Line", &details.cmdline);
                        render_path_well(ui, "Executable Binary", &details.exe_path);
                        render_path_well(ui, "Working Directory", &details.cwd);
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(RichText::new("Close").size(11.5).color(palette.text_primary))
                            .fill(palette.bg_button)
                            .rounding(Rounding::same(999.0))
                            .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)))
                            .min_size(egui::vec2(80.0, 26.0));
                        if ui.add(btn).clicked() {
                            is_open = false;
                        }
                    });
                });
            });

        self.proc_properties_modal_open = is_open;
    }

    pub(in crate::app) fn render_proc_memory_maps_modal(&mut self, ctx: &Context, palette: &crate::theme::ThemePalette) {
        if let Some((pid, res)) = self.proc_maps_receiver.lock().unwrap().take() {
            if self.proc_maps_pid == pid {
                self.proc_maps_loading = false;
                match res {
                    Ok(maps) => self.proc_maps_data = Some(maps),
                    Err(e) => self.proc_maps_error = Some(e),
                }
            }
        }

        if !self.proc_maps_modal_open {
            return;
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.proc_maps_modal_open = false;
            return;
        }

        let mut is_open = self.proc_maps_modal_open;
        let screen = ctx.screen_rect();
        let modal_w = 780.0_f32.min(screen.width() - 40.0).max(450.0);
        let max_h = (screen.height() - 60.0).max(460.0);

        let window_id = egui::Id::new("proc_maps_modal_dialog");
        let drag_offset = ctx.data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset"))).unwrap_or_default();

        egui::Window::new("Memory Maps")
            .id(window_id)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .current_pos(screen.center() + drag_offset)
            .pivot(egui::Align2::CENTER_CENTER)
            .min_width(modal_w)
            .max_width(modal_w)
            .default_height(520.0)
            .max_height(max_h)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(17, 19, 27))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                    .rounding(Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 8.0),
                        blur: 24.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(160),
                    })
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0)),
            )
            .show(ctx, |ui| {
                crate::modals::render_modal_titlebar(ui, &format!("Memory Maps: {} (PID {})", self.proc_maps_name, self.proc_maps_pid), &mut is_open);
                ui.add_space(8.0);

                // Search & Counter bar
                ui.horizontal(|ui| {
                    Frame::none()
                        .fill(Color32::from_rgb(22, 25, 35))
                        .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)))
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(crate::lucide::SEARCH).size(11.0).color(palette.text_muted));
                                ui.add(egui::TextEdit::singleline(&mut self.proc_maps_search).hint_text("Filter address, permissions, or library...").desired_width(240.0).frame(false));
                                if !self.proc_maps_search.is_empty() {
                                    if ui.add(egui::Button::new(RichText::new(crate::lucide::X).size(10.0).color(palette.text_muted)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE)).clicked() {
                                        self.proc_maps_search.clear();
                                    }
                                }
                            });
                        });

                    if let Some(ref maps) = self.proc_maps_data {
                        Frame::none().fill(palette.bg_button).rounding(Rounding::same(999.0)).inner_margin(egui::Margin::symmetric(9.0, 3.5)).show(ui, |ui| {
                            ui.label(RichText::new(format!("{} mappings", maps.len())).size(10.5).color(palette.text_muted));
                        });
                    }
                });

                ui.add_space(8.0);

                if self.proc_maps_loading {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.add_space(8.0);
                        ui.label(RichText::new("Reading memory mappings...").size(12.0).color(palette.text_muted));
                    });
                    ui.add_space(40.0);
                } else if let Some(ref err) = self.proc_maps_error {
                    ui.add_space(16.0);
                    ui.label(RichText::new(format!("Error: {}", err)).size(12.0).color(palette.danger));
                    ui.add_space(16.0);
                } else if let Some(ref maps) = self.proc_maps_data {
                    let filter = self.proc_maps_search.trim().to_lowercase();
                    let matching: Vec<&crate::procmgr::MemoryMapEntry> = maps
                        .iter()
                        .filter(|entry| {
                            filter.is_empty()
                                || entry.address.to_lowercase().contains(&filter)
                                || entry.pathname.to_lowercase().contains(&filter)
                                || entry.perms.contains(&filter)
                        })
                        .collect();

                    if matching.is_empty() {
                        ui.add_space(20.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("No matching memory mappings found.").size(11.5).color(palette.text_muted));
                        });
                        ui.add_space(20.0);
                    } else {
                        // Sticky Header
                        ui.horizontal(|ui| {
                            ui.add_sized([180.0, 18.0], egui::Label::new(RichText::new("Address Range").size(11.0).strong().color(palette.text_secondary)));
                            ui.add_sized([50.0, 18.0], egui::Label::new(RichText::new("Perms").size(11.0).strong().color(palette.text_secondary)));
                            ui.add_sized([70.0, 18.0], egui::Label::new(RichText::new("Offset").size(11.0).strong().color(palette.text_secondary)));
                            ui.add_sized([55.0, 18.0], egui::Label::new(RichText::new("Device").size(11.0).strong().color(palette.text_secondary)));
                            ui.label(RichText::new("Mapping / Path").size(11.0).strong().color(palette.text_secondary));
                        });
                        ui.separator();

                        let row_height = 20.0_f32;
                        let total_rows = matching.len();
                        ScrollArea::vertical()
                            .max_height((max_h - 140.0).max(100.0))
                            .auto_shrink([false, false])
                            .show_rows(ui, row_height, total_rows, |ui, row_range| {
                                for idx in row_range {
                                    if let Some(entry) = matching.get(idx) {
                                        ui.horizontal(|ui| {
                                            ui.add_sized([180.0, 18.0], egui::Label::new(RichText::new(&entry.address).size(10.5).monospace().color(palette.text_primary)));
                                            let perms_color = if entry.perms.contains('x') {
                                                Color32::from_rgb(52, 211, 153)
                                            } else if entry.perms.contains('w') {
                                                Color32::from_rgb(251, 191, 36)
                                            } else {
                                                palette.text_muted
                                            };
                                            ui.add_sized([50.0, 18.0], egui::Label::new(RichText::new(&entry.perms).size(10.5).monospace().color(perms_color)));
                                            ui.add_sized([70.0, 18.0], egui::Label::new(RichText::new(&entry.offset).size(10.5).monospace().color(palette.text_muted)));
                                            ui.add_sized([55.0, 18.0], egui::Label::new(RichText::new(&entry.dev).size(10.5).monospace().color(palette.text_muted)));
                                            let path_display = if entry.pathname.is_empty() { "[anon]".to_string() } else { entry.pathname.clone() };
                                            ui.add(egui::Label::new(RichText::new(path_display).size(10.5).monospace().color(palette.text_primary)).truncate());
                                        });
                                    }
                                }
                            });
                    }
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(RichText::new("Close").size(11.5).color(palette.text_primary))
                            .fill(palette.bg_button)
                            .rounding(Rounding::same(999.0))
                            .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)))
                            .min_size(egui::vec2(80.0, 26.0));
                        if ui.add(btn).clicked() {
                            is_open = false;
                        }
                    });
                });
            });

        self.proc_maps_modal_open = is_open;
    }

    pub(in crate::app) fn render_proc_open_files_modal(&mut self, ctx: &Context, palette: &crate::theme::ThemePalette) {
        if let Some((pid, res)) = self.proc_open_files_receiver.lock().unwrap().take() {
            if self.proc_open_files_pid == pid {
                self.proc_open_files_loading = false;
                match res {
                    Ok(files) => self.proc_open_files_data = Some(files),
                    Err(e) => self.proc_open_files_error = Some(e),
                }
            }
        }

        if !self.proc_open_files_modal_open {
            return;
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.proc_open_files_modal_open = false;
            return;
        }

        let mut is_open = self.proc_open_files_modal_open;
        let screen = ctx.screen_rect();
        let modal_w = 680.0_f32.min(screen.width() - 40.0).max(420.0);
        let max_h = (screen.height() - 60.0).max(440.0);

        let window_id = egui::Id::new("proc_open_files_modal_dialog");
        let drag_offset = ctx.data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset"))).unwrap_or_default();

        egui::Window::new("Open Files")
            .id(window_id)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .current_pos(screen.center() + drag_offset)
            .pivot(egui::Align2::CENTER_CENTER)
            .min_width(modal_w)
            .max_width(modal_w)
            .default_height(480.0)
            .max_height(max_h)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(17, 19, 27))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                    .rounding(Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 8.0),
                        blur: 24.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(160),
                    })
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0)),
            )
            .show(ctx, |ui| {
                crate::modals::render_modal_titlebar(ui, &format!("Open Files: {} (PID {})", self.proc_open_files_name, self.proc_open_files_pid), &mut is_open);
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    Frame::none()
                        .fill(Color32::from_rgb(22, 25, 35))
                        .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)))
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(crate::lucide::SEARCH).size(11.0).color(palette.text_muted));
                                ui.add(egui::TextEdit::singleline(&mut self.proc_open_files_search).hint_text("Filter file descriptor or path...").desired_width(240.0).frame(false));
                                if !self.proc_open_files_search.is_empty() {
                                    if ui.add(egui::Button::new(RichText::new(crate::lucide::X).size(10.0).color(palette.text_muted)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE)).clicked() {
                                        self.proc_open_files_search.clear();
                                    }
                                }
                            });
                        });

                    if let Some(ref files) = self.proc_open_files_data {
                        Frame::none().fill(palette.bg_button).rounding(Rounding::same(999.0)).inner_margin(egui::Margin::symmetric(9.0, 3.5)).show(ui, |ui| {
                            ui.label(RichText::new(format!("{} open files", files.len())).size(10.5).color(palette.text_muted));
                        });
                    }
                });

                ui.add_space(8.0);

                if self.proc_open_files_loading {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.add_space(8.0);
                        ui.label(RichText::new("Reading open file descriptors...").size(12.0).color(palette.text_muted));
                    });
                    ui.add_space(40.0);
                } else if let Some(ref err) = self.proc_open_files_error {
                    ui.add_space(16.0);
                    ui.label(RichText::new(format!("Error: {}", err)).size(12.0).color(palette.danger));
                    ui.add_space(16.0);
                } else if let Some(ref files) = self.proc_open_files_data {
                    let filter = self.proc_open_files_search.trim().to_lowercase();
                    let matching: Vec<&crate::procmgr::OpenFileEntry> = files
                        .iter()
                        .filter(|entry| {
                            filter.is_empty()
                                || entry.fd.contains(&filter)
                                || entry.path.to_lowercase().contains(&filter)
                        })
                        .collect();

                    if matching.is_empty() {
                        ui.add_space(20.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("No matching open files found.").size(11.5).color(palette.text_muted));
                        });
                        ui.add_space(20.0);
                    } else {
                        // Sticky Header
                        ui.horizontal(|ui| {
                            ui.add_sized([45.0, 18.0], egui::Label::new(RichText::new("FD").size(11.0).strong().color(palette.text_secondary)));
                            ui.label(RichText::new("Target Resource / Path").size(11.0).strong().color(palette.text_secondary));
                        });
                        ui.separator();

                        let row_height = 20.0_f32;
                        let total_rows = matching.len();
                        ScrollArea::vertical()
                            .max_height((max_h - 140.0).max(100.0))
                            .auto_shrink([false, false])
                            .show_rows(ui, row_height, total_rows, |ui, row_range| {
                                for idx in row_range {
                                    if let Some(entry) = matching.get(idx) {
                                        ui.horizontal(|ui| {
                                            ui.add_sized([45.0, 18.0], egui::Label::new(RichText::new(&entry.fd).size(10.5).monospace().color(palette.accent_light)));
                                            ui.add(egui::Label::new(RichText::new(&entry.path).size(10.5).monospace().color(palette.text_primary)).truncate());
                                        });
                                    }
                                }
                            });
                    }
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(RichText::new("Close").size(11.5).color(palette.text_primary))
                            .fill(palette.bg_button)
                            .rounding(Rounding::same(999.0))
                            .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)))
                            .min_size(egui::vec2(80.0, 26.0));
                        if ui.add(btn).clicked() {
                            is_open = false;
                        }
                    });
                });
            });

        self.proc_open_files_modal_open = is_open;
    }

    pub(in crate::app) fn render_proc_affinity_modal(&mut self, ctx: &Context, palette: &crate::theme::ThemePalette) {
        if let Some((pid, res)) = self.proc_affinity_receiver.lock().unwrap().take() {
            if self.proc_affinity_pid == pid {
                self.proc_affinity_loading = false;
                match res {
                    Ok(cores) => {
                        let mut mask = vec![false; self.proc_affinity_total_cores];
                        for c in cores {
                            if c < self.proc_affinity_total_cores {
                                mask[c] = true;
                            }
                        }
                        if mask.iter().any(|&b| b) {
                            self.proc_affinity_cores = mask;
                        }
                    }
                    Err(e) => self.proc_affinity_error = Some(e),
                }
            }
        }

        if !self.proc_affinity_modal_open {
            return;
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.proc_affinity_modal_open = false;
            return;
        }

        let mut is_open = self.proc_affinity_modal_open;
        let mut apply_affinity = false;
        let screen = ctx.screen_rect();
        let modal_w = 480.0_f32.min(screen.width() - 40.0).max(360.0);
        let max_h = (screen.height() - 60.0).max(400.0);

        let window_id = egui::Id::new("proc_affinity_modal_dialog");
        let drag_offset = ctx.data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset"))).unwrap_or_default();

        egui::Window::new("Set CPU Affinity")
            .id(window_id)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .current_pos(screen.center() + drag_offset)
            .pivot(egui::Align2::CENTER_CENTER)
            .min_width(modal_w)
            .max_width(modal_w)
            .default_height(380.0)
            .max_height(max_h)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(17, 19, 27))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                    .rounding(Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 8.0),
                        blur: 24.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(160),
                    })
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0)),
            )
            .show(ctx, |ui| {
                crate::modals::render_modal_titlebar(ui, &format!("Set Affinity: {} (PID {})", self.proc_affinity_name, self.proc_affinity_pid), &mut is_open);
                ui.add_space(8.0);

                ui.label(RichText::new("Select which CPU cores this process is permitted to execute on:").size(11.5).color(palette.text_secondary));
                ui.add_space(6.0);

                // Quick buttons
                ui.horizontal(|ui| {
                    let btn_all = egui::Button::new(RichText::new("Select All").size(10.5).color(palette.text_primary))
                        .fill(palette.bg_button)
                        .rounding(Rounding::same(999.0))
                        .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)));
                    if ui.add(btn_all).clicked() {
                        for c in &mut self.proc_affinity_cores {
                            *c = true;
                        }
                    }

                    let btn_none = egui::Button::new(RichText::new("Deselect All").size(10.5).color(palette.text_muted))
                        .fill(palette.bg_button)
                        .rounding(Rounding::same(999.0))
                        .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)));
                    if ui.add(btn_none).clicked() {
                        for c in &mut self.proc_affinity_cores {
                            *c = false;
                        }
                    }
                });

                ui.add_space(8.0);

                if self.proc_affinity_loading {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(RichText::new("Reading affinity mask...").size(11.5).color(palette.text_muted));
                    });
                    ui.add_space(30.0);
                } else {
                    Frame::none()
                        .fill(Color32::from_rgb(22, 25, 35))
                        .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                                let total = self.proc_affinity_cores.len();
                                let cols = if total > 8 { 4 } else { 2 };
                                egui::Grid::new("proc_affinity_grid").num_columns(cols).spacing(egui::vec2(16.0, 8.0)).show(ui, |ui| {
                                    for i in 0..total {
                                        ui.checkbox(&mut self.proc_affinity_cores[i], format!("CPU {}", i));
                                        if (i + 1) % cols == 0 {
                                            ui.end_row();
                                        }
                                    }
                                });
                            });
                        });
                }

                if let Some(ref err) = self.proc_affinity_error {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("Error: {}", err)).size(11.0).color(palette.danger));
                }

                ui.add_space(12.0);

                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_apply = egui::Button::new(RichText::new("Apply Affinity").size(11.5).strong().color(palette.accent_text))
                            .fill(palette.accent)
                            .rounding(Rounding::same(999.0))
                            .stroke(Stroke::NONE)
                            .min_size(egui::vec2(110.0, 28.0));
                        if ui.add(btn_apply).clicked() {
                            apply_affinity = true;
                        }

                        let btn_cancel = egui::Button::new(RichText::new("Cancel").size(11.5).color(palette.text_secondary))
                            .fill(palette.bg_button)
                            .rounding(Rounding::same(999.0))
                            .stroke(Stroke::new(1.0_f32, palette.border.gamma_multiply(0.4)))
                            .min_size(egui::vec2(80.0, 28.0));
                        if ui.add(btn_cancel).clicked() {
                            is_open = false;
                        }
                    });
                });
            });

        self.proc_affinity_modal_open = is_open;

        if apply_affinity {
            let sel_cores: Vec<usize> = self.proc_affinity_cores.iter().enumerate().filter(|(_, &b)| b).map(|(i, _)| i).collect();
            if sel_cores.is_empty() {
                self.proc_affinity_error = Some("At least one CPU core must be selected".to_string());
            } else {
                let pid = self.proc_affinity_pid;
                let expected_start = self.proc_affinity_start_marker;
                if let Some(ref hid) = self.proc_affinity_host_id {
                    if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == *hid).cloned() {
                        let host_name = host.name.clone();
                        let cores_clone = sel_cores.clone();
                        let results = self.remote_process_results.clone();
                        let ctx = ctx.clone();
                        self.sensors_top_apps_status_msg = Some((format!("Setting CPU affinity for PID {} on {}…", pid, host_name), false, Instant::now()));
                        launcher_core::runtime_work::spawn(move || {
                            let result = crate::procmgr::set_remote_affinity(&host, pid, &cores_clone, expected_start);
                            let message = match result {
                                Ok(()) => (format!("Applied CPU affinity for PID {} on {}", pid, host_name), false),
                                Err(error) => (format!("Failed to set CPU affinity for PID {} on {}: {}", pid, host_name, error), true),
                            };
                            results.lock().unwrap().push_back(message);
                            ctx.request_repaint();
                        });
                    }
                } else {
                    match crate::procmgr::set_local_affinity(pid, &sel_cores, expected_start) {
                        Ok(_) => {
                            self.sensors_top_apps_status_msg = Some((format!("Applied CPU affinity for PID {}", pid), false, Instant::now()));
                        }
                        Err(e) => {
                            self.sensors_top_apps_status_msg = Some((format!("Failed to set affinity: {}", e), true, Instant::now()));
                        }
                    }
                }
                self.proc_affinity_modal_open = false;
            }
        }
    }

    pub(in crate::app) fn execute_proc_signal(&mut self, pid: u32, sig: &str, action_desc: &str, host_id: Option<&str>, expected_start: Option<u64>, ctx: &egui::Context) {
        if let Some(hid) = host_id {
            if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == hid).cloned() {
                let Some(lifetime) = self.remote_host_lifetime(&host) else { return };
                let host_name = host.name.clone();
                let hid_clone = hid.to_string();
                let sig_str = sig.to_string();
                let snapshots_arc = self.remote_sensors_snapshots.clone();
                let last_fetch_arc = self.remote_sensors_last_fetch.clone();
                let errors_arc = self.remote_sensors_errors.clone();
                let lifetimes_arc = self.remote_host_lifetimes.clone();
                let results = self.remote_process_results.clone();
                let ctx = ctx.clone();

                self.sensors_top_apps_status_msg = Some((format!("Sending signal to PID {} on {}…", pid, host_name), false, Instant::now()));
                launcher_core::runtime_work::spawn(move || {
                    let result = crate::procmgr::send_remote_signal(&host, pid, &sig_str, expected_start);
                    let message = match result {
                        Ok(()) => (format!("Sent SIG{} to remote process PID {} on {}", sig_str, pid, host_name), false),
                        Err(error) => (format!("Failed to signal PID {} on {}: {}", pid, host_name, if error.trim().is_empty() { "remote command failed" } else { error.trim() }), true),
                    };
                    let lifetimes = lifetimes_arc.lock().unwrap();
                    if !remote_host_lifetime_matches(&lifetimes, &hid_clone, &lifetime) { return; }
                    results.lock().unwrap().push_back(message);
                    ctx.request_repaint();
                    drop(lifetimes);
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    if let Ok(snap) = crate::sensors::query_remote_sensors(&host, true, true, false, false, false, false, false, false, false) {
                        let lifetimes = lifetimes_arc.lock().unwrap();
                        if !remote_host_lifetime_matches(&lifetimes, &hid_clone, &lifetime) { return; }
                        snapshots_arc.lock().unwrap().insert(hid_clone.clone(), Arc::new(snap));
                        last_fetch_arc.lock().unwrap().insert(hid_clone.clone(), Instant::now());
                        errors_arc.lock().unwrap().remove(&hid_clone);
                    }
                });
            }
        } else {
            match crate::procmgr::send_local_signal(pid, sig, expected_start) {
                Ok(_) => {
                    self.sensors_top_apps_status_msg = Some((format!("{} process PID {}", action_desc, pid), false, Instant::now()));
                }
                Err(e) => {
                    self.sensors_top_apps_status_msg = Some((format!("Failed to send signal: {}", e), true, Instant::now()));
                }
            }
        }
        if sig == "TERM" || sig == "KILL" {
            if self.sensors_top_apps_selected_pid == Some(pid) {
                self.sensors_top_apps_selected_pid = None;
            }
        }
    }
}
