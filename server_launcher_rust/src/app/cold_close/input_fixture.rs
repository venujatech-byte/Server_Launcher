//! Synthetic pointer/input checks shared by the gate and native Settings lab.
use egui::{Event, FullOutput, Modifiers, PointerButton, Shape};

pub(in crate::app) fn click(mut draw: impl FnMut(Vec<Event>) -> FullOutput, label: &str) {
    draw(vec![]);
    let output = draw(vec![]);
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
    draw(vec![Event::PointerMoved(pos), button(true)]);
    draw(vec![button(false)]);
}

pub(in crate::app) fn fill(
    mut draw: impl FnMut(Vec<Event>) -> FullOutput,
    label: &str,
    text: &str,
) {
    click(&mut draw, label);
    let out = draw(vec![Event::Text(text.into())]);
    assert!(!out
        .shapes
        .iter()
        .any(|entry| matches!(&entry.shape, Shape::Text(t) if t.galley.text().contains(text))));
}
