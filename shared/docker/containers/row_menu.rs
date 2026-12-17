//! Container row actions and fields hidden on narrower screens.

use super::{
    backend::Container,
    chip,
    lifecycle_backend::{actions, Action},
    DetailTab, RowAction,
};
use crate::docker::page;
use egui::Ui;

pub(super) fn show(
    ui: &mut Ui,
    row: &Container,
    [_, status_width, image_width, ports_width]: [f32; 4],
    color: egui::Color32,
    stale: bool,
    can_change: bool,
    remote: bool,
) -> Option<RowAction> {
    let mut chosen = None;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            page::row_menu(ui, |ui| {
                if status_width == 0.0 {
                    chip(ui, &format!("● {}", row.state), color);
                }
                if image_width == 0.0 {
                    ui.label(&row.image);
                }
                if ports_width == 0.0 && !row.ports.is_empty() {
                    if row.scope().0 {
                        chip(ui, "Public", page::theme(ui).warning);
                    }
                    ui.label(&row.ports);
                }
                let mut item = |ui: &mut Ui, label, action, enabled| {
                    if ui
                        .add_enabled(enabled, egui::Button::new(label))
                        .on_disabled_hover_text(if stale {
                            "Waiting for the engine connection."
                        } else {
                            "Wait for pending actions to finish and refresh the container list."
                        })
                        .clicked()
                    {
                        chosen = Some(action);
                        ui.close_menu();
                    }
                };
                item(
                    ui,
                    "Show details",
                    RowAction::Show(DetailTab::Overview),
                    !stale,
                );
                item(ui, "Show logs", RowAction::Show(DetailTab::Logs), !stale);
                let available = actions(&row.state)
                    .iter()
                    .copied()
                    .filter(|action| !matches!(action, Action::Rename | Action::Remove));
                if available.clone().next().is_some() {
                    ui.add_space(4.0);
                }
                for action in available {
                    item(ui, action.label(), RowAction::Review(action), can_change);
                }
                if remote
                    && ui
                        .add_enabled(
                            !stale && row.state == "running",
                            egui::Button::new("Open container terminal"),
                        )
                        .on_hover_text("Open a shell inside this container over SSH")
                        .on_disabled_hover_text(
                            "A running container and active engine connection are required.",
                        )
                        .clicked()
                {
                    chosen = Some(RowAction::SshTerminal);
                    ui.close_menu();
                }
            });
        },
    );
    chosen
}
