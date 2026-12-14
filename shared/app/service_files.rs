impl LauncherApp {
    pub(in crate::app) fn render_systemd_files_tab(
        &mut self,
        ui: &mut Ui,
        s: &SystemdService,
        user_mode: bool,
        host_opt: Option<&SshRemoteHost>,
    ) {
        let p = self.palette();
        let context = (host_opt.map(|host| host.id.as_str()).unwrap_or("local").to_string(), user_mode);
        if self.systemd_editor_context.as_ref() != Some(&context) {
            if self.systemd_file_content != self.systemd_file_original {
                ui.label(RichText::new("Unsaved edits belong to another host or scope. Return there to save or revert them before opening this editor.").color(p.warning));
                return;
            }
            self.systemd_editor_context = Some(context);
            self.systemd_selected_file = None;
            self.systemd_file_content.clear();
            self.systemd_file_original.clear();
            self.systemd_file_status_msg = None;
        }
        let (files_info, is_files_loading) = self.load_systemd_unit_files(&s.name, user_mode, host_opt);

        // Determine available files
        let mut available_paths = Vec::new();
        if let Some(ref fp) = files_info.fragment_path {
            available_paths.push((fp.clone(), false, s.name.clone()));
        }
        for dp in &files_info.drop_in_paths {
            let name = Path::new(dp).file_name().and_then(|n| n.to_str()).unwrap_or(dp).to_string();
            available_paths.push((dp.clone(), true, name));
        }

        if self.systemd_selected_file.is_none() && !available_paths.is_empty() {
            let (first_path, _, _) = &available_paths[0];
            self.systemd_selected_file = Some(first_path.clone());
        }

        let cur_path = self.systemd_selected_file.clone().unwrap_or_default();
        let file_cache_key = format!("{}:{}", host_opt.map(|h| h.id.as_str()).unwrap_or("local"), cur_path);
        let read_key = PendingSudoAction::ReadUnitFile { path: cur_path.clone(), user_mode }.key(host_opt.map(|host| host.id.as_str()));
        let is_content_in_flight = self.systemd_actions_in_flight.lock().unwrap().contains(&read_key);

        // Auto-read selected file into editor if cached or trigger async read
        if !cur_path.is_empty() {
            if let Ok(cache) = self.systemd_file_content_cache.lock() {
                if let Some(Ok(content)) = cache.get(&file_cache_key) {
                    if self.systemd_file_original.is_empty() && self.systemd_file_content.is_empty() {
                        self.systemd_file_content = content.clone();
                        self.systemd_file_original = content.clone();
                    }
                } else if !cache.contains_key(&file_cache_key) && !is_content_in_flight {
                    self.trigger_systemd_file_read(&cur_path, user_mode, host_opt);
                }
            }
        }

        // File selector strip: long unit names cannot push the action controls offscreen.
        ScrollArea::horizontal().id_salt(("unit_file_tabs", host_opt.map(|host| host.id.as_str()), &s.name))
            .auto_shrink([false, true]).max_height(30.0).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            ui.label(RichText::new("Unit Files:").size(11.5).strong().color(p.text_muted));
            if is_files_loading {
                ui.spinner();
            }

            let mut switch_to_path = None;
            for (path, is_dropin, label) in &available_paths {
                let is_current = self.systemd_selected_file.as_deref() == Some(path.as_str());
                let icon = if *is_dropin { crate::lucide::PACKAGE } else { crate::lucide::FILE_TEXT };
                let btn = egui::Button::new(
                    RichText::new(format!("{} {}", icon, label))
                        .size(11.0)
                        .color(if is_current { p.accent_text } else { p.text_secondary }),
                )
                .fill(if is_current { p.accent } else { p.bg_button })
                .stroke(if is_current { Stroke::NONE } else { Stroke::new(1.0_f32, p.border.gamma_multiply(0.5)) })
                .rounding(Rounding::same(8.0)).wrap_mode(egui::TextWrapMode::Truncate);
                let file_width = ui.fonts(|fonts| fonts.layout_no_wrap(label.clone(), egui::FontId::proportional(11.0), p.text_primary).size().x + 28.0).min(180.0);
                if ui.add_sized([file_width, 24.0], btn).hover_tip(format!("Path: {}\nType: {}", path, if *is_dropin { "Drop-In Override" } else { "Primary Unit File" })).clicked() {
                    switch_to_path = Some(path.clone());
                }
            }

            if let Some(new_p) = switch_to_path {
                if self.systemd_file_content != self.systemd_file_original {
                    self.systemd_file_status_msg = Some(("Save or revert changes before switching files.".into(), true));
                    return;
                }
                self.systemd_selected_file = Some(new_p.clone());
                self.systemd_file_status_msg = None;
                let target_file_cache_key = format!("{}:{}", host_opt.map(|h| h.id.as_str()).unwrap_or("local"), new_p);
                let cached_opt = self.systemd_file_content_cache.lock().ok().and_then(|c| c.get(&target_file_cache_key).cloned());
                if let Some(Ok(content)) = cached_opt {
                    self.systemd_file_content = content.clone();
                    self.systemd_file_original = content;
                } else {
                    self.systemd_file_content.clear();
                    self.systemd_file_original.clear();
                    self.trigger_systemd_file_read(&new_p, user_mode, host_opt);
                }
            }

        });
        });
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            // + New Drop-In Button
            let btn_new_dropin = egui::Button::new(
                RichText::new(format!("{} New Drop-In", crate::lucide::PLUS)).size(11.0).strong().color(p.accent_text),
            )
            .fill(p.accent)
            .rounding(Rounding::same(999.0));
            if ui.add(btn_new_dropin).hover_tip("Create a new configuration drop-in override (e.g. override.conf)").clicked() {
                self.systemd_new_dropin_open = !self.systemd_new_dropin_open;
            }

            // Refresh Files button
            let btn_ref = egui::Button::new(RichText::new(format!("{} Refresh", crate::lucide::REFRESH_CW)).size(11.0).color(p.text_secondary))
                .fill(p.bg_button)
                .rounding(Rounding::same(999.0));
            if ui.add_enabled(self.systemd_file_content == self.systemd_file_original, btn_ref).hover_tip("Save or revert edits before reloading files from disk").clicked() {
                let cache_key = format!("{}:{}:{}", host_opt.map(|h| h.id.as_str()).unwrap_or("local"), s.name, user_mode);
                if let Ok(mut c) = self.systemd_files_cache.lock() {
                    c.remove(&cache_key);
                }
                if let Ok(mut c) = self.systemd_file_content_cache.lock() {
                    c.clear();
                }
                self.systemd_selected_file = None;
                self.systemd_file_content.clear();
                self.systemd_file_original.clear();
                self.trigger_systemd_unit_files_fetch(&s.name, user_mode, host_opt);
            }
        });

        // New Drop-In Dialog Card (if open)
        if self.systemd_new_dropin_open {
            ui.add_space(4.0);
            Frame::none()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.4)))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} Create New Drop-In Override for {}", crate::lucide::PACKAGE, s.name)).size(13.0).strong().color(p.accent));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(RichText::new(crate::lucide::CLOSE).size(12.0).color(p.text_muted)).clicked() {
                                self.systemd_new_dropin_open = false;
                            }
                        });
                    });
                    ui.label(RichText::new("Drop-ins safely extend or override unit settings without modifying package-managed files.").size(10.5).color(p.text_muted));
                    ui.add_space(4.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Filename:").size(11.0).color(p.text_secondary));
                        ui.add(egui::TextEdit::singleline(&mut self.systemd_new_dropin_name).desired_width(160.0).font(egui::TextStyle::Monospace));
                        let dropin_dir_preview = if user_mode {
                            format!("~/.config/systemd/user/{}.d/{}", s.name, self.systemd_new_dropin_name.trim())
                        } else {
                            format!("/etc/systemd/system/{}.d/{}", s.name, self.systemd_new_dropin_name.trim())
                        };
                        ui.label(RichText::new(format!("{} {}", crate::lucide::CHEVRON_RIGHT, dropin_dir_preview)).size(10.5).color(p.text_muted));
                    });

                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 3.0);
                        ui.label(RichText::new("Templates:").size(10.5).color(p.text_muted));
                        let templates = [
                            ("ExecStart Override", "[Service]\nExecStart=\nExecStart=/usr/bin/my-app --flags\n"),
                            ("Environment Vars", "[Service]\nEnvironment=\"PORT=8080\"\nEnvironment=\"NODE_ENV=production\"\n"),
                            ("Restart Policy", "[Service]\nRestart=always\nRestartSec=5s\n"),
                            ("Resource Limits", "[Service]\nMemoryMax=2G\nCPUQuota=100%\n"),
                            ("Empty", "[Service]\n"),
                        ];
                        for (idx, (t_name, t_body)) in templates.iter().enumerate() {
                            let btn = egui::Button::new(RichText::new(*t_name).size(10.5).color(if self.systemd_new_dropin_template == idx { p.accent_text } else { p.accent }))
                                .fill(if self.systemd_new_dropin_template == idx { p.accent } else { p.bg_button })
                                .rounding(Rounding::same(999.0));
                            if ui.add(btn).clicked() {
                                self.systemd_new_dropin_template = idx;
                                self.systemd_new_dropin_content = t_body.to_string();
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.add(egui::TextEdit::multiline(&mut self.systemd_new_dropin_content).code_editor()
                        .font(egui::FontId::monospace(11.5)).text_color(p.text_secondary).desired_rows(4).desired_width(ui.available_width()));
                    ui.horizontal(|ui| {
                        let btn_create = egui::Button::new(RichText::new(format!("{} Create Drop-In", crate::lucide::CHECK)).size(11.0).strong().color(Color32::WHITE))
                            .fill(Color32::from_rgb(16, 185, 129))
                            .rounding(Rounding::same(999.0));
                        if ui.add(btn_create).clicked() {
                            if self.systemd_file_content != self.systemd_file_original {
                                self.systemd_file_status_msg = Some(("Save or revert the current file before creating a drop-in.".into(), true));
                                return;
                            }
                            let name = self.systemd_new_dropin_name.trim();
                            let name = if name.ends_with(".conf") { name.to_string() } else { format!("{}.conf", name) };
                            if let Err(error) = crate::systemd::validate_drop_in_name(&name).and_then(|_| crate::systemd::validate_unit_name(&s.name)) {
                                self.systemd_file_status_msg = Some((error, true)); return;
                            }
                            let path = if user_mode {
                                if host_opt.is_some() { format!("~/.config/systemd/user/{}.d/{}", s.name, name) }
                                else { match crate::systemd::user_unit_directory() {
                                    Ok(directory) => directory.join(format!("{}.d", s.name)).join(&name).to_string_lossy().into_owned(),
                                    Err(error) => { self.systemd_file_status_msg = Some((error, true)); return; }
                                }}
                            } else { format!("/etc/systemd/system/{}.d/{}", s.name, name) };
                            self.queue_systemd_action(PendingSudoAction::CreateDropIn { path, content: self.systemd_new_dropin_content.clone(), user_mode }, host_opt, None);
                        }
                    });
                });
        }

        ui.add_space(6.0);

        // Editor Control Card Header
        let cur_path = self.systemd_selected_file.clone().unwrap_or_default();
        let is_dropin = cur_path.contains(".d/");
        let is_modified = self.systemd_file_content != self.systemd_file_original;
        let file_cache_key = format!("{}:{}", host_opt.map(|host| host.id.as_str()).unwrap_or("local"), cur_path);
        let save_key = PendingSudoAction::SaveUnitFile { path: cur_path.clone(), content: String::new(), user_mode }.key(host_opt.map(|host| host.id.as_str()));
        let delete_key = PendingSudoAction::DeleteDropIn { path: cur_path.clone(), user_mode }.key(host_opt.map(|host| host.id.as_str()));
        let file_busy = { let work = self.systemd_actions_in_flight.lock().unwrap(); work.contains(&save_key) || work.contains(&delete_key) };
        let file_loaded = self.systemd_file_content_cache.lock().unwrap().get(&file_cache_key).is_some_and(|content| content.is_ok());

        Frame::none()
            .fill(p.bg_card)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0))
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let path_width = (ui.available_width() - 108.0 - if is_modified { 100.0 } else { 0.0 }).max(0.0);
                    ui.add_sized([path_width, 20.0], egui::Label::new(RichText::new(format!("{} {}", if is_dropin { crate::lucide::PACKAGE } else { crate::lucide::FILE_TEXT }, &cur_path))
                        .size(11.0).monospace().color(p.info)).truncate().halign(egui::Align::Min)).hover_tip(&cur_path);
                    ui.label(RichText::new(if is_dropin { "Drop-in override" } else { "Primary unit" }).size(10.0).color(p.text_muted));
                    if is_modified { ui.label(RichText::new("● Unsaved").size(10.5).color(p.warning)); }
                });
                // A horizontal row must size to its controls, leaving the remaining height for the editor.
                ui.horizontal_wrapped(|ui| {
                    ui.set_min_height(24.0);
                    ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
                        ui.spacing_mut().item_spacing.x = 6.0;

                        // Quick restart service button
                        let btn_restart = egui::Button::new(RichText::new(format!("{} Restart Service", crate::lucide::REFRESH_CW)).size(10.5).color(p.text_secondary))
                            .fill(p.bg_button)
                            .rounding(Rounding::same(999.0));
                        if ui.add(btn_restart).hover_tip("Restart service to activate new configuration").clicked() {
                            self.queue_systemd_action(PendingSudoAction::ServiceAction { unit: s.name.clone(), action: "restart", user_mode }, host_opt, None);
                        }

                        // Delete Drop-In (if dropin)
                        if is_dropin {
                            let btn_del = egui::Button::new(RichText::new(format!("{} Delete Drop-In", crate::lucide::TRASH)).size(10.5).strong().color(Color32::WHITE))
                                .fill(p.danger)
                                .rounding(Rounding::same(999.0));
                            if ui.add_enabled(!is_modified && !file_busy, btn_del).hover_tip("Save or revert edits before deleting this drop-in").clicked() {
                                self.queue_systemd_action(PendingSudoAction::DeleteDropIn { path: cur_path.clone(), user_mode }, host_opt, None);
                            }
                        }

                        // Revert Button
                        if is_modified {
                            let btn_revert = egui::Button::new(RichText::new("Revert").size(10.5).color(p.text_secondary))
                                .fill(p.bg_button)
                                .rounding(Rounding::same(999.0));
                            if ui.add(btn_revert).hover_tip("Discard changes and restore original file").clicked() {
                                self.systemd_file_content = self.systemd_file_original.clone();
                            }
                        }

                        // Save & Reload Button
                        let btn_save = egui::Button::new(
                            RichText::new(format!("{} Save & Reload", crate::lucide::SAVE)).size(10.5).strong().color(Color32::WHITE),
                        )
                        .fill(if is_modified { p.accent } else { p.bg_button })
                        .rounding(Rounding::same(999.0));
                        if ui.add_enabled(file_loaded && is_modified && !file_busy, btn_save).hover_tip("Save file to disk and execute systemctl daemon-reload").clicked() {
                            self.queue_systemd_action(PendingSudoAction::SaveUnitFile { path: cur_path.clone(), content: self.systemd_file_content.clone(), user_mode }, host_opt, None);
                        }
                });
            });

        // Status banner
        if let Some((ref msg, is_err)) = self.systemd_file_status_msg {
            ui.add_space(4.0);
            Frame::none()
                .fill(if is_err { p.danger.gamma_multiply(0.2) } else { p.bg_card })
                .stroke(Stroke::new(1.0_f32, if is_err { p.danger } else { p.accent }))
                .rounding(Rounding::same(6.0))
                .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(msg).size(11.0).color(if is_err { p.danger } else { p.accent }));
                });
        }

        ui.add_space(4.0);

        // Code Editor Viewport
        let edit_h = (ui.available_height() - 16.0).max(0.0);
        Frame::none()
            .fill(p.terminal_bg)
            .stroke(Stroke::new(1.0_f32, p.border.gamma_multiply(0.6)))
            .rounding(Rounding::same(8.0))
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .show(ui, |ui| {
                ui.set_height(edit_h);
                ScrollArea::both()
                    .id_salt(("systemd_file_editor_scroll", &cur_path))
                    .max_height(edit_h).drag_to_scroll(false)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.systemd_file_content)
                                .id_salt(("systemd_file_editor", &cur_path)).interactive(file_loaded && {
                                    let work = self.systemd_actions_in_flight.lock().unwrap();
                                    !work.contains(&save_key) && !work.contains(&delete_key)
                                })
                                .font(egui::FontId::monospace(11.5)).text_color(p.log_stdout).frame(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(25)
                                .code_editor()
                                .lock_focus(true),
                        );
                    });
            });
    }
}
