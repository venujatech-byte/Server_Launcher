//! Drive the real Security panel while the disposable eframe process owns
//! the actual LauncherApp and vault. Never export the synthetic key.
use super::{LauncherApp, FACTOR};
use crate::app::{AppSettingsStorage, SettingsTab};
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub(super) const UPDATED: &str = "replacement disposable authentication fixture";

pub(super) fn exercise(app: &mut LauncherApp) {
    app.settings_modal_open = true;
    app.settings_active_tab = SettingsTab::Security;
    let ctx = egui::Context::default();
    let draw = |app: &mut LauncherApp, focused, events: Vec<Event>| {
        let typing = events
            .iter()
            .any(|e| matches!(e, Event::Key { .. } | Event::Paste(_) | Event::Text(_)));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 768.0))),
                focused,
                events,
                ..Default::default()
            },
            |ctx| {
                if !app.cold_close_frame(ctx) {
                    assert!(!typing, "Vault input reached workspace shortcuts");
                    app.render_settings_modal(ctx, &app.palette());
                }
            },
        );
        assert!(output.platform_output.copied_text.is_empty());
        output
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
    let fill = |app: &mut LauncherApp, label: &str, text: &str| {
        click(app, label);
        let out = draw(app, true, vec![Event::Text(text.into())]);
        assert!(!out
            .shapes
            .iter()
            .any(|entry| matches!(&entry.shape, Shape::Text(t) if t.galley.text().contains(text))));
    };
    let finish = |app: &mut LauncherApp| {
        let limit = Instant::now() + Duration::from_secs(90);
        while !matches!(&app.settings_storage, AppSettingsStorage::Protected(profile) if profile.config().is_some())
        {
            assert!(Instant::now() < limit, "Vault owner was not returned");
            draw(app, true, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    click(app, "Change password");
    fill(app, "Current password", FACTOR);
    for key in [Key::A, Key::X] {
        draw(
            app,
            true,
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            }],
        );
    }
    draw(
        app,
        true,
        vec![
            Event::WindowFocused(false),
            Event::Paste("discard".into()),
            Event::WindowFocused(true),
        ],
    );
    click(app, "Set up recovery key");
    let mut key = Zeroizing::new(String::new());
    for entry in draw(app, true, vec![]).shapes {
        if let Shape::Text(t) = entry.shape {
            let glyph = t.galley.text();
            if glyph.len() == 1 {
                key.push_str(glyph);
            }
        }
    }
    assert_eq!(key.len(), 43);
    click(app, "I saved the key");
    fill(app, "All 43 characters of the new key", &key);
    drop(key);
    fill(app, "Current password", FACTOR);
    click(app, "Save recovery key");
    finish(app);
    click(app, "Replace recovery key");
    click(app, "Cancel");
    click(app, "Change password");
    fill(app, "Current password", FACTOR);
    fill(app, "New password (at least 12 characters)", UPDATED);
    fill(app, "Repeat new password", UPDATED);
    click(app, "Change password");
    finish(app);
    click(app, "Lock and close");
    draw(app, false, vec![]);
    click(app, "Lock and close");
    click(app, "Cancel");
    assert!(!app.closing_for_lock());
    click(app, "Lock and close");
    click(app, "Confirm lock and close");
    assert!(app.closing_for_lock(), "Idle saved profile must close");
}
