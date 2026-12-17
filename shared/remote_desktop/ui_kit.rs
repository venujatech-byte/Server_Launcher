//! Shared UI kit for the "Edit Remote PC" dialog.
//!
//! Surfaces are deliberately borderless: separation comes from tonal fills,
//! spacing and radius only. The exception is the 2px keyboard focus ring.

use crate::theme::ThemePalette;
use egui::{
    Color32, Frame, Key, Label, Rect, Response, RichText, Rounding, Sense, Stroke, TextStyle, Ui,
    Vec2, WidgetText,
};

const CARD_RADIUS: f32 = 12.0;
const CONTROL_RADIUS: f32 = 9.0;
const FIELD_HEIGHT: f32 = 33.0;

pub(crate) fn focus_ring(
    ui: &Ui,
    palette: &ThemePalette,
    response: &Response,
    rect: Rect,
    radius: f32,
) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            Rounding::same(radius + 2.0),
            Stroke::new(2.0_f32, palette.accent),
        );
        if response.gained_focus() { response.scroll_to_me(None); }
    }
}

include!("ui_kit/cards.rs");
include!("ui_kit/fields.rs");
include!("ui_kit/layout.rs");
include!("ui_kit/buttons.rs");
include!("ui_kit/test_status.rs");
include!("ui_kit/scrollbar.rs");
include!("ui_kit/dialog.rs");
