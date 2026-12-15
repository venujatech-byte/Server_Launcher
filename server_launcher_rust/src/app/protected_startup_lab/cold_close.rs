//! Drive the real Settings panel with synthetic pointer events while the
//! disposable eframe process owns the actual LauncherApp and vault.
use super::LauncherApp;
use crate::app::SettingsTab;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Shape};

pub(super) fn exercise(app: &mut LauncherApp) {
    app.settings_modal_open = true;
    app.settings_active_tab = SettingsTab::Security;
    let ctx = egui::Context::default();
    let draw = |app: &mut LauncherApp, focused, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 768.0))),
                focused,
                events,
                ..Default::default()
            },
            |ctx| {
                assert!(!app.cold_close_frame(ctx));
                app.render_settings_modal(ctx, &app.palette());
            },
        )
    };
    let click = |app: &mut LauncherApp, label: &str| {
        draw(app, true, vec![]);
        let output = draw(app, true, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                Shape::Text(text) if text.galley.text() == label => {
                    let point = text.galley.rect.center() + text.pos.to_vec2();
                    entry.clip_rect.contains(point).then_some(point)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing enabled Security control: {label}"));
        let button = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        draw(app, true, vec![Event::PointerMoved(pos), button(true)]);
        draw(app, true, vec![button(false)]);
    };
    click(app, "Lock and close");
    draw(app, false, vec![]);
    click(app, "Lock and close");
    click(app, "Cancel");
    assert!(!app.closing_for_lock());
    click(app, "Lock and close");
    click(app, "Confirm lock and close");
    assert!(app.closing_for_lock(), "Idle saved profile must close");
}
