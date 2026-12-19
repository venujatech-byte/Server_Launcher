use super::{vault_input::SecretField, AppSettingsStorage, LauncherApp};
use crate::{remote_desktop::credentials::DesktopProtocol, theme::ThemePalette};
use eframe::egui::{self, Context, FontId, Ui, RichText};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

#[derive(Default)]
pub(super) struct State {
    prompt: Option<Prompt>,
    failures: u32,
    next_attempt: Option<Instant>,
}

struct Prompt {
    id: String,
    protocol: Option<DesktopProtocol>,
    pin_available: bool,
    factor: SecretField,
    error: Option<String>,
    revealed: Option<(Zeroizing<String>, Instant)>,
}

impl State {
    pub(super) fn open(&mut self, id: String, protocol: Option<DesktopProtocol>, pin_available: bool) {
        self.prompt = Some(Prompt {
            id, protocol, pin_available,
            factor: SecretField::default(), error: None, revealed: None,
        });
    }

    pub(super) fn close(&mut self) {
        self.prompt = None;
    }

    pub(super) fn is_open(&self) -> bool {
        self.prompt.is_some()
    }
}

impl LauncherApp {
    pub(super) fn render_saved_password_reveal(&mut self, ctx: &Context, palette: &ThemePalette) {
        if !ctx.input(|input| input.focused && input.viewport().minimized != Some(true))
            || ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.saved_password_reveal.close();
            return;
        }
        let state = &mut self.saved_password_reveal;
        let AppSettingsStorage::Protected(owner) = &self.settings_storage else {
            state.close();
            return;
        };
        let Some(home) = self.config_path.parent().and_then(std::path::Path::parent) else {
            state.close();
            return;
        };
        let Some(prompt) = &mut state.prompt else { return };
        if owner.config().is_none() {
            state.close();
            return;
        }
        let now = Instant::now();
        if prompt.revealed.as_ref().is_some_and(|(_, until)| now >= *until) {
            state.close();
            return;
        }
        let mut open = true;
        let mut close_clicked = false;
        let dialog = egui::Id::new("saved_password_reveal");
        crate::modals::modal_backdrop(ctx, dialog);
        egui::Window::new("View saved password")
            .id(dialog)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .title_bar(false)
            .frame(egui::Frame::window(&ctx.style()).fill(palette.bg_card)
                .rounding(16.0).inner_margin(egui::Margin::same(18.0)))
            .resizable(false)
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                let width = 330.0_f32.min((ctx.screen_rect().width() - 64.0).max(120.0));
                ui.set_width(width);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(crate::lucide::LOCK).size(17.0).color(palette.accent));
                    ui.label(RichText::new("View saved password").size(16.0).strong().color(palette.text_primary));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new(crate::lucide::X).color(palette.text_muted)).fill(palette.bg_button).stroke(egui::Stroke::NONE).rounding(99.0).min_size(egui::vec2(26.0, 26.0))).on_hover_text("Close").clicked() {
                            close_clicked = true;
                        }
                    });
                });
                let protocol = prompt.protocol.map_or("SSH", |protocol| protocol.label());
                egui::Frame::none().fill(palette.bg_subtle).rounding(10.0).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width((width - 24.0).max(0.0));
                    ui.label(RichText::new(format!("Saved {protocol} password")).size(11.5).color(palette.text_muted));
                    if let Some(host) = owner.config().and_then(|config| config.ssh_hosts.iter().find(|host| host.id == prompt.id)) {
                        ui.label(RichText::new(host.name.as_str()).size(13.0).strong().color(palette.text_primary));
                    }
                });
                if let Some((secret, until)) = &prompt.revealed {
                    ui.label("Visible until you close this window or switch away.");
                    egui::Frame::none().fill(palette.bg_input).rounding(8.0).inner_margin(10.0).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| paint_secret(ui, secret, palette.text_primary));
                    });
                    ui.label(format!("Hiding in {} seconds", until.saturating_duration_since(now).as_secs() + 1));
                    ctx.request_repaint_after(Duration::from_millis(250));
                    if ui.button("Hide password").clicked() {
                        close_clicked = true;
                    }
                    return;
                }
                if !prompt.pin_available {
                    ui.label("Set up a 4-digit PIN in Security settings to view saved passwords.");
                    return;
                }
                ui.label(RichText::new("Confirm your PIN").size(12.0).strong().color(palette.text_primary));
                let field = prompt.factor.show_pin(ui, "reveal_factor_pin", "Enter 4-digit PIN");
                let wait = state.next_attempt.and_then(|next| next.checked_duration_since(now));
                if let Some(wait) = wait {
                    ui.label(format!("Try again in {} seconds", wait.as_secs() + 1));
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                if let Some(error) = &prompt.error {
                    ui.colored_label(palette.danger, error);
                }
                let ready = wait.is_none() && prompt.factor.valid_pin();
                ui.add_space(4.0);
                let verify = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let button = egui::Button::new(RichText::new("Verify and reveal").size(12.0).strong().color(if ready { palette.accent_text } else { palette.text_muted }))
                        .fill(if ready { palette.accent } else { palette.bg_button })
                        .stroke(egui::Stroke::NONE).rounding(8.0).min_size(egui::vec2(132.0, 31.0));
                    let verify = ui.add_enabled(ready, button).clicked();
                    if crate::remote_desktop::ui_kit::secondary_button(ui, "Cancel", palette).clicked() {
                        close_clicked = true;
                    }
                    verify
                }).inner;
                if ready && (verify || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) {
                    let result = owner.reveal_saved_password(home, &prompt.id, prompt.protocol, prompt.factor.secret());
                    prompt.factor.clear();
                    match result {
                        Ok(secret) => {
                            state.failures = 0;
                            state.next_attempt = None;
                            prompt.error = None;
                            prompt.revealed = Some((secret, Instant::now() + Duration::from_secs(30)));
                        }
                        Err(_) => {
                            state.failures = state.failures.saturating_add(1);
                            let seconds = (1_u64 << state.failures.min(5)).min(30);
                            state.next_attempt = Some(Instant::now() + Duration::from_secs(seconds));
                            prompt.error = Some("Verification failed or the saved credential is unavailable.".into());
                            ctx.request_repaint_after(Duration::from_secs(1));
                        }
                    }
                }
            });
        if !open || close_clicked {
            state.close();
        }
    }
}

// Draw separate glyphs so the complete password never enters an egui text
// edit, label, selection, or cached layout job. The owned secret is zeroized
// when the window closes, loses focus, or expires.
fn paint_secret(ui: &mut Ui, secret: &str, color: egui::Color32) {
    let font = FontId::monospace(15.0);
    let width = ui.available_width().max(20.0);
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut glyphs = Vec::new();
    for character in secret.chars() {
        let galley = ui.painter().layout_no_wrap(character.to_string(), font.clone(), color);
        if x > 0.0 && x + galley.size().x > width {
            x = 0.0;
            y += 22.0;
        }
        glyphs.push((egui::vec2(x, y), galley.clone()));
        x += galley.size().x;
    }
    let (response, painter) = ui.allocate_painter(egui::vec2(width, y + 22.0), egui::Sense::hover());
    for (offset, galley) in glyphs {
        painter.galley(response.rect.min + offset, galley, color);
    }
}
