#[derive(Debug, Clone)]
enum ProcAction {
    Properties { pid: u32, name: String, cpu: f32, mem: u64 },
    MemoryMaps { pid: u32, name: String },
    OpenFiles { pid: u32, name: String },
    SetPriority { pid: u32, nice: i32 },
    SetAffinity { pid: u32, name: String },
    Stop { pid: u32 },
    Resume { pid: u32 },
    Terminate { pid: u32 },
    ForceStop { pid: u32 },
}

fn render_process_context_menu(
    ui: &mut egui::Ui,
    pid: u32,
    name: &str,
    cpu: f32,
    mem: u64,
    proc_action: &mut Option<ProcAction>,
    p: &crate::theme::ThemePalette,
    windows_process_host: bool,
) {
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.bg_fill = Color32::TRANSPARENT;
        ui.visuals_mut().widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 18);
        ui.visuals_mut().widgets.hovered.rounding = Rounding::same(4.0);
        ui.visuals_mut().widgets.active.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 28);
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 1.0);

        let item = |ui: &mut egui::Ui, label: &str, shortcut: &str| -> egui::Response {
            let desired_size = egui::vec2(210.0, 24.0);
            let (rect, resp) = ui.allocate_exact_size(desired_size, egui::Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, Rounding::same(4.0), Color32::from_rgba_unmultiplied(255, 255, 255, 18));
            }
            ui.painter().text(
                egui::pos2(rect.left() + 10.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(12.0),
                p.text_primary,
            );
            if !shortcut.is_empty() {
                ui.painter().text(
                    egui::pos2(rect.right() - 10.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    shortcut,
                    egui::FontId::proportional(11.0),
                    p.text_muted,
                );
            }
            resp
        };

        if windows_process_host {
            if item(ui, "End task", "Ctrl+T").clicked() {
                *proc_action = Some(ProcAction::Terminate { pid });
                ui.close_menu();
            }
            return;
        }

        // 1. Properties (Alt+Return)
        if item(ui, "Properties", "Alt+Return").clicked() {
            *proc_action = Some(ProcAction::Properties {
                pid,
                name: name.to_string(),
                cpu,
                mem,
            });
            ui.close_menu();
        }

        ui.add_space(2.0);
        ui.separator();
        ui.add_space(2.0);

        // 2. Memory Maps (Ctrl+M)
        if item(ui, "Memory Maps", "Ctrl+M").clicked() {
            *proc_action = Some(ProcAction::MemoryMaps {
                pid,
                name: name.to_string(),
            });
            ui.close_menu();
        }

        // 3. Open Files (Ctrl+O)
        if item(ui, "Open Files", "Ctrl+O").clicked() {
            *proc_action = Some(ProcAction::OpenFiles {
                pid,
                name: name.to_string(),
            });
            ui.close_menu();
        }

        ui.add_space(2.0);
        ui.separator();
        ui.add_space(2.0);

        // 4. Change Priority (Submenu)
        ui.menu_button(RichText::new("Change Priority").size(12.0).color(p.text_primary), |ui| {
            ui.set_min_width(170.0);
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 1.0);
            let prios = [
                ("Realtime (-20)", -20),
                ("High (-10)", -10),
                ("Above Normal (-5)", -5),
                ("Normal (0)", 0),
                ("Below Normal (5)", 5),
                ("Low / Idle (19)", 19),
            ];
            for (p_label, nice) in prios {
                if item(ui, p_label, "").clicked() {
                    *proc_action = Some(ProcAction::SetPriority { pid, nice });
                    ui.close_menu();
                }
            }
        });

        // 5. Set Affinity... (Alt+S)
        if item(ui, "Set Affinity...", "Alt+S").clicked() {
            *proc_action = Some(ProcAction::SetAffinity {
                pid,
                name: name.to_string(),
            });
            ui.close_menu();
        }

        ui.add_space(2.0);
        ui.separator();
        ui.add_space(2.0);

        // 6. Stop... (Ctrl+S)
        if item(ui, "Stop...", "Ctrl+S").clicked() {
            *proc_action = Some(ProcAction::Stop { pid });
            ui.close_menu();
        }

        // 7. Resume (Ctrl+C)
        if item(ui, "Resume", "Ctrl+C").clicked() {
            *proc_action = Some(ProcAction::Resume { pid });
            ui.close_menu();
        }

        // 8. Terminate... (Ctrl+T)
        if item(ui, "Terminate...", "Ctrl+T").clicked() {
            *proc_action = Some(ProcAction::Terminate { pid });
            ui.close_menu();
        }

        // 9. Force Stop... (Ctrl+K)
        if item(ui, "Force Stop...", "Ctrl+K").clicked() {
            *proc_action = Some(ProcAction::ForceStop { pid });
            ui.close_menu();
        }
    });
}
