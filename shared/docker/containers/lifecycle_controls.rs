//! Render the lifecycle action toolbar for the selected container.

use super::{dialog_lifecycle::Lifecycle, lifecycle_backend::{Action, actions}};
use crate::docker::{valid_container_id, Engine};
use egui::{RichText, Ui};
use serde_json::Value;

impl Lifecycle {
    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        details: &Value,
        stale: bool,
        captions: bool,
    ) {
        let id = details["Id"].as_str().unwrap_or_default();
        let name = details["Name"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches('/');
        let state = details["State"]["Status"].as_str().unwrap_or_default();
        let busy = self.busy(engine);
        if !valid_container_id(id) || name.is_empty() {
            return;
        }
        let available = actions(state);
        let p = crate::docker::page::theme(ui);
        let reason = if stale {
            "Refresh the inventory before changing this container."
        } else {
            "A job is already running on this engine."
        };
        let mut requested = None;
        // This toolbar is laid out from the trailing edge of the header.
        if available.contains(&Action::Stop) {
            let icon = crate::lucide::STOP_FILLED;
            let label = if captions {
                format!("{icon}  Stop")
            } else {
                icon.into()
            };
            let button = egui::Button::new(RichText::new(label).color(egui::Color32::WHITE))
                .fill(p.danger)
                .stroke(egui::Stroke::NONE)
                .rounding(100.0)
                .min_size(egui::Vec2::splat(ui.spacing().interact_size.y));
            if ui
                .add_enabled(!busy && !stale, crate::docker::page::focus_button(button))
                .on_hover_text("Stop container")
                .on_disabled_hover_text(reason)
                .clicked()
            {
                requested = Some(Action::Stop);
            }
        }
        if available
            .iter()
            .any(|action| matches!(action, Action::Rename | Action::Remove))
        {
            ui.menu_button("⋯", |ui| {
                for &action in available
                    .iter()
                    .filter(|action| matches!(action, Action::Rename | Action::Remove))
                {
                    if ui
                        .add_enabled(!busy && !stale, egui::Button::new(action.label()))
                        .on_disabled_hover_text(reason)
                        .clicked()
                    {
                        requested = Some(action);
                        ui.close_menu();
                    }
                }
            })
            .response
            .on_hover_text("More container actions");
        }
        for &action in available.iter().rev() {
            let (icon, fill, text) = match action {
                Action::Restart => (crate::lucide::REFRESH_CW, p.info_subtle, p.info),
                Action::Pause => (crate::lucide::PAUSE, p.bg_button, p.text_primary),
                Action::Unpause => (crate::lucide::PLAY, p.bg_button, p.text_primary),
                Action::Start => (crate::lucide::PLAY_FILLED, p.accent, p.accent_text),
                _ => continue,
            };
            let label = if captions {
                format!("{icon}  {}", action.label())
            } else {
                icon.into()
            };
            let button = egui::Button::new(RichText::new(label).color(text))
                .fill(fill)
                .rounding(100.0)
                .min_size(egui::Vec2::splat(ui.spacing().interact_size.y));
            if ui
                .add_enabled(!busy && !stale, crate::docker::page::focus_button(button))
                .on_hover_text(action.label())
                .on_disabled_hover_text(reason)
                .clicked()
            {
                requested = Some(action);
            }
        }
        if let Some(action) = requested {
            let _ = self.review_action(details, action);
        }
    }
}
