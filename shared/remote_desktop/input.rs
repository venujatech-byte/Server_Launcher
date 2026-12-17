use super::{keymap::keysym, vnc::Input};
use egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Vec2};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostShortcut {
    Fullscreen,
    Screenshot,
    Recording,
    Disconnect,
    SendKeys,
    #[cfg(windows)]
    ReleaseCapture,
}

pub(crate) fn host_shortcut(key: u32) -> Option<HostShortcut> {
    match u8::try_from(key).ok()?.to_ascii_uppercase() {
        b'F' => Some(HostShortcut::Fullscreen),
        b'S' => Some(HostShortcut::Screenshot),
        b'R' => Some(HostShortcut::Recording),
        b'D' => Some(HostShortcut::Disconnect),
        b'K' => Some(HostShortcut::SendKeys),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct Capture {
    active: bool,
    keyboard_capture: bool,
    held: HashMap<Key, (u32, Option<Key>)>,
    modifiers: Modifiers,
    buttons: u8,
    extra_buttons: u8,
    position: [u16; 2],
    wheel: Vec2,
    left_handed_mouse: bool,
    disable_smooth_scrolling: bool,
    // The Windows hook can own modifiers; the egui path owns them otherwise.
    native_modifiers: bool,
    paste_from_ui: bool,
}

impl Capture {
    #[cfg(windows)]
    pub(crate) fn set_native_modifiers(&mut self, active: bool, mut send: impl FnMut(Input)) {
        if self.native_modifiers != active {
            self.release_keys(&mut send);
            self.native_modifiers = active;
        }
    }

    pub(crate) fn new(left_handed_mouse: bool, disable_smooth_scrolling: bool) -> Self {
        Self {
            keyboard_capture: true,
            left_handed_mouse,
            disable_smooth_scrolling,
            ..Default::default()
        }
    }

    pub(crate) fn keyboard_capture(&self) -> bool {
        self.keyboard_capture
    }

    pub(crate) fn set_keyboard_capture(&mut self, enabled: bool, mut send: impl FnMut(Input)) {
        self.keyboard_capture = enabled;
        if !enabled {
            self.release_inputs(&mut send);
        }
    }

    pub(crate) fn events<'a>(
        &mut self,
        events: impl IntoIterator<Item = &'a Event>,
        modifiers: Modifiers,
        focused: bool,
        canvas: Rect,
        clip: Rect,
        size: [usize; 2],
        hover: Option<Pos2>,
        mut send: impl FnMut(Input),
    ) {
        if !focused {
            self.release_inputs(&mut send);
            return;
        }
        let visible = canvas.intersect(clip);
        let mut events = events.into_iter().peekable();
        while let Some(event) = events.next() {
            // Avoid filling the wire queue with hover positions that are already obsolete.
            if self.buttons == 0
                && self.extra_buttons == 0
                && matches!(event, Event::PointerMoved(_))
                && matches!(events.peek(), Some(Event::PointerMoved(_)))
            {
                continue;
            }
            match *event {
                Event::Text(ref text) | Event::Ime(egui::ImeEvent::Commit(ref text))
                    if self.active || self.keyboard_capture =>
                {
                    // Text can mirror a physical key. An IME commit is the composed result.
                    let committed = matches!(event, Event::Ime(_));
                    for ch in text.chars() {
                        if !ch.is_ascii() || (committed && !ch.is_ascii_control()) {
                            send(Input::UnicodeText(ch));
                        }
                    }
                }
                Event::Copy | Event::Cut | Event::Paste(_)
                    if self.active || self.keyboard_capture =>
                {
                    if matches!(event, Event::Paste(_)) {
                        self.paste_from_ui = true;
                    }
                    let key = match event {
                        Event::Copy => b'c',
                        Event::Cut => b'x',
                        Event::Paste(_) => b'v',
                        _ => unreachable!(),
                    };
                    #[cfg(not(windows))]
                    let shift = modifiers.shift;
                    #[cfg(windows)]
                    let shift = modifiers.shift || (!modifiers.ctrl
                        && self.modifiers.ctrl && self.modifiers.shift);
                    self.sync_modifiers(Modifiers { ctrl: true, shift, ..modifiers }, &mut send);
                    for pressed in [true, false] {
                        send(Input::Key {
                            keysym: u32::from(key),
                            physical_key: None,
                            pressed,
                        });
                    }
                    self.sync_modifiers(modifiers, &mut send);
                }
                Event::WindowFocused(false) => self.release_inputs(&mut send),
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    if pressed && !visible.contains(pos) {
                        self.release_inputs(&mut send);
                    } else if let Some(button) = extra_mouse_button(button) {
                        if pressed {
                            self.active = true;
                            self.extra_buttons |= button;
                        } else if self.extra_buttons & button != 0 {
                            self.extra_buttons &= !button;
                        } else {
                            continue;
                        }
                        self.position = remote_position(pos, canvas, size);
                        send(Input::PointerExtra {
                            x: self.position[0],
                            y: self.position[1],
                            button,
                            pressed,
                        });
                    } else if let Some(mask) = mouse_button(button, self.left_handed_mouse) {
                        if pressed {
                            self.active = true;
                            self.buttons |= mask;
                        } else if self.buttons & mask != 0 {
                            self.buttons &= !mask;
                        } else {
                            continue;
                        }
                        self.position = remote_position(pos, canvas, size);
                        send(self.pointer(self.buttons));
                    }
                }
                Event::PointerMoved(pos)
                    if visible.contains(pos) || self.buttons != 0 || self.extra_buttons != 0 =>
                {
                    let position = remote_position(pos, canvas, size);
                    if position != self.position {
                        self.position = position;
                        send(Input::PointerMove {
                            x: self.position[0],
                            y: self.position[1],
                            buttons: self.buttons,
                        });
                    }
                }
                Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } if self.active || self.keyboard_capture => {
                    if !pressed && matches!(key, Key::V | Key::Insert) {
                        let paste_from_ui = std::mem::take(&mut self.paste_from_ui);
                        // egui-winit consumes Ctrl+V on press, but emits Paste only for text.
                        // An image-only clipboard leaves just the release on Linux as well.
                        if key == Key::V && modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd
                            && !self.native_modifiers && !paste_from_ui && !self.held.contains_key(&key)
                        {
                            self.sync_modifiers(modifiers, &mut send);
                            for pressed in [true, false] {
                                send(Input::Key { keysym: u32::from(b'v'), physical_key, pressed });
                            }
                        }
                    }
                    self.sync_modifiers(modifiers, &mut send);
                    if pressed && !repeat {
                        if let Some(keysym) = keysym(key) {
                            self.held.insert(key, (keysym, physical_key));
                            send(Input::Key {
                                keysym,
                                physical_key,
                                pressed: true,
                            });
                        }
                    } else if !pressed {
                        if let Some((keysym, physical_key)) = self.held.remove(&key) {
                            send(Input::Key {
                                keysym,
                                physical_key,
                                pressed: false,
                            });
                        }
                    }
                }
                Event::MouseWheel { unit, delta, .. }
                    if self.active && hover.is_some_and(|pos| visible.contains(pos)) =>
                {
                    let multiplier = match unit {
                        MouseWheelUnit::Point => 1.0 / 40.0,
                        MouseWheelUnit::Line | MouseWheelUnit::Page => 1.0,
                    };
                    let steps = if self.disable_smooth_scrolling {
                        self.wheel = Vec2::ZERO;
                        [delta.x.signum(), delta.y.signum()]
                    } else {
                        self.wheel += delta * multiplier;
                        let steps = [self.wheel.x.trunc(), self.wheel.y.trunc()];
                        self.wheel -= egui::vec2(steps[0], steps[1]);
                        steps
                    };
                    for (step, positive, negative) in
                        [(steps[0], 1 << 5, 1 << 6), (steps[1], 1 << 3, 1 << 4)]
                    {
                        let bit = if step > 0.0 { positive } else { negative };
                        for _ in 0..(step.abs() as u8).min(16) {
                            send(self.pointer(self.buttons | bit));
                            send(self.pointer(self.buttons));
                        }
                    }
                }
                _ => {}
            }
        }
        if self.active || self.keyboard_capture {
            self.sync_modifiers(modifiers, &mut send);
        }
    }

    pub(crate) fn release(&mut self, mut send: impl FnMut(Input)) {
        self.keyboard_capture = false;
        self.release_inputs(&mut send);
    }

    pub(crate) fn release_inputs(&mut self, mut send: impl FnMut(Input)) {
        self.active = false;
        self.release_keys(&mut send);
        for (button, bit) in [(1, 1), (2, 2)] {
            if self.extra_buttons & bit != 0 {
                send(Input::PointerExtra {
                    x: self.position[0],
                    y: self.position[1],
                    button,
                    pressed: false,
                });
            }
        }
        self.extra_buttons = 0;
        if self.buttons != 0 {
            self.buttons = 0;
            send(self.pointer(0));
        }
        self.wheel = Vec2::ZERO;
    }

    fn release_keys(&mut self, mut send: impl FnMut(Input)) {
        self.paste_from_ui = false;
        for (_, (keysym, physical_key)) in self.held.drain() {
            send(Input::Key {
                keysym,
                physical_key,
                pressed: false,
            });
        }
        self.sync_modifiers(Modifiers::NONE, &mut send);
    }

    fn sync_modifiers(&mut self, next: Modifiers, mut send: impl FnMut(Input)) {
        #[cfg(windows)]
        if self.native_modifiers {
            return;
        }
        let previous = self.modifiers;
        for (keysym, old, pressed) in [
            (0xffe1, previous.shift, next.shift),
            (0xffe3, previous.ctrl, next.ctrl),
            (0xffe9, previous.alt, next.alt),
            (0xffeb, previous.mac_cmd, next.mac_cmd),
        ] {
            if old != pressed {
                send(Input::Key {
                    keysym,
                    physical_key: None,
                    pressed,
                });
            }
        }
        self.modifiers = next;
    }

    fn pointer(&self, buttons: u8) -> Input {
        Input::Pointer {
            x: self.position[0],
            y: self.position[1],
            buttons,
        }
    }
}

pub(super) fn events_outside_overlay(
    events: &[Event],
    overlay: Option<Rect>,
    hover: Option<Pos2>,
) -> impl Iterator<Item = &Event> {
    events.iter().filter(move |event| match event {
        Event::PointerButton { pos, pressed: true, .. } => {
            !overlay.is_some_and(|rect| rect.contains(*pos))
        }
        Event::MouseWheel { .. } => {
            !overlay.zip(hover).is_some_and(|(rect, pos)| rect.contains(pos))
        }
        // A drag started on the remote desktop still needs its release event.
        _ => true,
    })
}

fn mouse_button(button: PointerButton, left_handed: bool) -> Option<u8> {
    match button {
        PointerButton::Primary => Some(if left_handed { 4 } else { 1 }),
        PointerButton::Middle => Some(2),
        PointerButton::Secondary => Some(if left_handed { 1 } else { 4 }),
        PointerButton::Extra1 | PointerButton::Extra2 => None,
    }
}

fn extra_mouse_button(button: PointerButton) -> Option<u8> {
    match button {
        PointerButton::Extra1 => Some(1),
        PointerButton::Extra2 => Some(2),
        _ => None,
    }
}

fn remote_position(pos: Pos2, canvas: Rect, [width, height]: [usize; 2]) -> [u16; 2] {
    let coordinate = |value: f32, span: f32, pixels: usize| {
        ((value / span) * pixels as f32).clamp(0.0, pixels.saturating_sub(1) as f32) as u16
    };
    [
        coordinate(pos.x - canvas.left(), canvas.width(), width),
        coordinate(pos.y - canvas.top(), canvas.height(), height),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_hover_without_dropping_drag_positions() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let mut capture = Capture::default();
        let mut packets = Vec::new();
        capture.events(
            &[
                Event::PointerMoved(Pos2::new(10.0, 10.0)),
                Event::PointerMoved(Pos2::new(20.0, 20.0)),
                Event::PointerButton {
                    pos: Pos2::new(20.0, 20.0),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerMoved(Pos2::new(30.0, 30.0)),
                Event::PointerMoved(Pos2::new(40.0, 40.0)),
            ],
            Modifiers::NONE,
            true,
            rect,
            rect,
            [100, 100],
            None,
            |event| packets.push(event),
        );
        assert!(matches!(packets.as_slice(), [
            Input::PointerMove { x: 20, .. },
            Input::Pointer { buttons: 1, .. },
            Input::PointerMove { x: 30, .. },
            Input::PointerMove { x: 40, .. },
        ]));
    }

    #[test]
    fn floating_overlay_only_consumes_local_pointer_input() {
        let inside = Pos2::new(10.0, 10.0);
        let outside = Pos2::new(80.0, 80.0);
        let overlay = Rect::from_min_size(Pos2::ZERO, Vec2::splat(40.0));
        let click = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let events = [
            click(inside, true),
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: Vec2::Y,
                modifiers: Modifiers::NONE,
            },
            click(inside, false),
            click(outside, true),
            Event::Text("a".into()),
        ];
        assert_eq!(
            events_outside_overlay(&events, Some(overlay), Some(inside)).collect::<Vec<_>>(),
            events[2..].iter().collect::<Vec<_>>(),
        );
    }

    #[test]
    fn maps_host_shortcuts_without_case_sensitivity() {
        assert_eq!(host_shortcut(b'F' as u32), Some(HostShortcut::Fullscreen));
        assert_eq!(host_shortcut(b's' as u32), Some(HostShortcut::Screenshot));
        assert_eq!(host_shortcut(b'R' as u32), Some(HostShortcut::Recording));
        assert_eq!(host_shortcut(b'd' as u32), Some(HostShortcut::Disconnect));
        assert_eq!(host_shortcut(b'K' as u32), Some(HostShortcut::SendKeys));
        assert_eq!(host_shortcut(b'x' as u32), None);
    }

    #[test]
    fn left_handed_mode_swaps_primary_and_secondary_buttons() {
        assert_eq!(mouse_button(PointerButton::Primary, false), Some(1));
        assert_eq!(mouse_button(PointerButton::Secondary, false), Some(4));
        assert_eq!(mouse_button(PointerButton::Primary, true), Some(4));
        assert_eq!(mouse_button(PointerButton::Secondary, true), Some(1));
        assert_eq!(mouse_button(PointerButton::Middle, true), Some(2));
    }

    #[test]
    fn forwards_non_ascii_text_once_without_replacing_physical_ascii_keys() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 50.0));
        let mut capture = Capture {
            active: true,
            ..Default::default()
        };
        let mut packets = Vec::new();
        capture.events(
            &[Event::Text("aé界".into())],
            Modifiers::NONE,
            true,
            rect,
            rect,
            [100, 50],
            None,
            |event| packets.push(event),
        );
        assert_eq!(packets, [Input::UnicodeText('é'), Input::UnicodeText('界')]);
    }

    #[test]
    fn copy_preserves_shift_with_keyboard_capture_enabled() {
        let mut capture = Capture::new(false, false);
        let mut keys = Vec::new();
        capture.events(
            &[Event::Copy],
            Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::NONE
            },
            true,
            Rect::NOTHING,
            Rect::NOTHING,
            [0, 0],
            None,
            |event| {
                if let Input::Key { keysym, pressed, .. } = event {
                    keys.push((keysym, pressed));
                }
            },
        );
        let c = u32::from(b'c');
        assert_eq!(keys, [(0xffe1, true), (0xffe3, true), (c, true), (c, false)]);
    }

    #[cfg(windows)]
    #[test]
    fn synthesized_copy_keeps_shift_if_the_modifiers_were_released_in_the_frame() {
        let mut capture = Capture::new(false, false);
        capture.modifiers = Modifiers { ctrl: true, shift: true, ..Modifiers::NONE };
        let mut keys = Vec::new();
        capture.events(
            &[Event::Copy], Modifiers::NONE, true,
            Rect::NOTHING, Rect::NOTHING, [0, 0], None, |event| {
                if let Input::Key { keysym, pressed, .. } = event {
                    keys.push((keysym, pressed));
                }
            },
        );
        assert_eq!(keys, [(0x63, true), (0x63, false), (0xffe1, false), (0xffe3, false)]);
    }

    #[test]
    fn paste_is_forwarded_once_with_or_without_local_text() {
        for (shift, has_local_text) in [(false, false), (false, true), (true, false), (true, true)] {
            let modifiers = Modifiers { ctrl: true, shift, command: true, ..Modifiers::NONE };
            let mut capture = Capture::new(false, false);
            let mut events = Vec::new();
            if has_local_text {
                events.push(Event::Paste("local text".into()));
            }
            events.push(Event::Key {
                key: Key::V,
                physical_key: Some(Key::V),
                pressed: false,
                repeat: false,
                modifiers,
            });
            let mut keys = Vec::new();
            capture.events(&events, modifiers, true, Rect::NOTHING, Rect::NOTHING, [0, 0], None,
                |input| {
                    if let Input::Key { keysym, pressed, .. } = input {
                        keys.push((keysym, pressed));
                    }
                });
            let mut expected = vec![(0xffe3, true), (0x76, true), (0x76, false)];
            if shift { expected.insert(0, (0xffe1, true)); }
            assert_eq!(keys, expected);
        }
    }

    #[test]
    fn paste_release_respects_focus_native_ownership_and_real_key_down() {
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        for (focused, hook, modifiers, down, expected) in [
            (false, false, ctrl, false, 0),
            (true, true, ctrl, false, 0),
            (true, false, Modifiers::NONE, false, 0),
            (true, false, Modifiers { alt: true, ..ctrl }, false, 0),
            (true, false, ctrl, true, 2),
        ] {
            let mut capture = Capture::new(false, false);
            capture.native_modifiers = hook;
            let key = |pressed| Event::Key {
                key: Key::V, physical_key: Some(Key::V), pressed, repeat: false, modifiers,
            };
            let mut forwarded = Vec::new();
            for event in down.then(|| key(true)).into_iter().chain([key(false)]) {
                capture.events([&event], modifiers, focused, Rect::NOTHING, Rect::NOTHING,
                    [0, 0], None, |e| {
                        if let Input::Key { keysym: 0x76, pressed, .. } = e { forwarded.push(pressed); }
                    });
            }
            assert_eq!(forwarded, [true, false][..expected]);
        }
    }

    #[cfg(windows)]
    #[test]
    fn modifier_ownership_releases_then_restores_egui() {
        let mut capture = Capture::new(false, false);
        let mut events = Vec::new();
        let mut send = |event| {
            if let Input::Key { keysym, pressed, .. } = event {
                events.push((keysym, pressed));
            }
        };
        let held = Modifiers { ctrl: true, ..Modifiers::NONE };
        capture.sync_modifiers(held, &mut send);
        capture.set_native_modifiers(true, &mut send);
        capture.sync_modifiers(held, &mut send);
        capture.set_native_modifiers(false, &mut send);
        capture.sync_modifiers(held, &mut send);
        assert_eq!(events, [(0xffe3, true), (0xffe3, false), (0xffe3, true)]);
    }

    #[test]
    fn keyboard_capture_forwards_keys_without_a_canvas_or_framebuffer() {
        let mut capture = Capture::new(false, false);
        let mut packets = Vec::new();
        capture.events(
            &[Event::Key {
                key: Key::A,
                physical_key: Some(Key::A),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            Modifiers::NONE,
            true,
            Rect::NOTHING,
            Rect::NOTHING,
            [0, 0],
            None,
            |event| packets.push(event),
        );
        assert_eq!(
            packets,
            [Input::Key {
                keysym: b'a' as u32,
                physical_key: Some(Key::A),
                pressed: true,
            }]
        );
        capture.set_keyboard_capture(false, |event| packets.push(event));
        assert!(!capture.keyboard_capture());
        assert_eq!(
            packets.last(),
            Some(&Input::Key {
                keysym: b'a' as u32,
                physical_key: Some(Key::A),
                pressed: false,
            })
        );
    }

    #[test]
    fn forwards_mixed_ime_commits_without_preedit_or_duplicate_key_text() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 50.0));
        let mut capture = Capture {
            active: true,
            ..Default::default()
        };
        let mut packets = Vec::new();
        capture.events(
            &[
                Event::Ime(egui::ImeEvent::Preedit("に".into())),
                Event::Ime(egui::ImeEvent::Commit("A日本語 1!\n".into())),
                Event::Text("A".into()), // Ordinary ASCII text is handled by the key path.
            ],
            Modifiers::NONE,
            true,
            rect,
            rect,
            [100, 50],
            None,
            |event| packets.push(event),
        );
        let expected: Vec<_> = "A日本語 1!".chars().map(Input::UnicodeText).collect();
        assert_eq!(packets, expected);
    }

    #[test]
    fn clamps_drag_coordinates_and_releases_buttons_and_modifiers() {
        let rect = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 50.0));
        let mut capture = Capture::default();
        let mut packets = Vec::new();
        capture.events(
            &[
                Event::PointerButton {
                    pos: rect.center(),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerMoved(egui::pos2(300.0, 90.0)),
            ],
            Modifiers::CTRL,
            true,
            rect,
            rect,
            [200, 100],
            None,
            |event| packets.push(event),
        );
        capture.release(|event| packets.push(event));
        assert_eq!(
            packets,
            [
                Input::Pointer {
                    x: 100,
                    y: 50,
                    buttons: 1
                },
                Input::PointerMove {
                    x: 199,
                    y: 99,
                    buttons: 1
                },
                Input::Key {
                    keysym: 0xffe3,
                    physical_key: None,
                    pressed: true
                },
                Input::Key {
                    keysym: 0xffe3,
                    physical_key: None,
                    pressed: false
                },
                Input::Pointer {
                    x: 199,
                    y: 99,
                    buttons: 0
                },
            ]
        );
    }

    #[test]
    fn releases_extra_mouse_buttons_when_capture_ends() {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 50.0));
        let mut capture = Capture::default();
        let mut packets = Vec::new();
        capture.events(
            &[Event::PointerButton {
                pos: rect.center(),
                button: PointerButton::Extra1,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            Modifiers::NONE,
            true,
            rect,
            rect,
            [200, 100],
            None,
            |event| packets.push(event),
        );
        capture.release(|event| packets.push(event));
        assert_eq!(
            packets,
            [
                Input::PointerExtra {
                    x: 100,
                    y: 50,
                    button: 1,
                    pressed: true,
                },
                Input::PointerExtra {
                    x: 100,
                    y: 50,
                    button: 1,
                    pressed: false,
                },
            ]
        );
    }

    #[test]
    fn skips_pointer_moves_that_map_to_the_same_remote_pixel() {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0));
        let mut capture = Capture::default();
        let mut packets = Vec::new();
        capture.events(
            &[Event::PointerButton {
                pos: egui::pos2(10.0, 10.0),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            Modifiers::NONE,
            true,
            rect,
            rect,
            [10, 10],
            None,
            |event| packets.push(event),
        );
        packets.clear();

        capture.events(
            &[
                Event::PointerMoved(egui::pos2(10.1, 10.1)),
                Event::PointerMoved(egui::pos2(10.2, 10.2)),
            ],
            Modifiers::NONE,
            true,
            rect,
            rect,
            [10, 10],
            None,
            |event| packets.push(event),
        );

        assert!(packets.is_empty());
    }
}
