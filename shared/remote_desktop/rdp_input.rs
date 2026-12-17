use super::vnc::Input;
use ironrdp::pdu::input::{
    fast_path::{FastPathInputEvent, KeyboardFlags},
    mouse::{MousePdu, PointerFlags},
    mouse_x::{MouseXPdu, PointerXFlags},
};

#[derive(Default)]
pub(crate) struct Encoder {
    buttons: u8,
    position: Option<(u16, u16)>,
}

impl Encoder {
    pub(crate) fn encode(&mut self, input: Input, out: &mut Vec<FastPathInputEvent>) {
        match input {
            Input::VncResize { .. }
            | Input::ClipboardText(_)
            | Input::ClipboardImage(..)
            | Input::ClipboardFiles(_)
            | Input::DownloadClipboardFiles { .. }
            | Input::CancelClipboardDownload => {}
            #[cfg(windows)]
            Input::RdpKeyboardSync(flags) => {
                use ironrdp::pdu::input::fast_path::SynchronizeFlags;
                out.push(FastPathInputEvent::SyncEvent(SynchronizeFlags::from_bits_truncate(flags)));
            }
            #[cfg(target_os = "windows")]
            Input::RdpKey {
                scan_code,
                extended,
                pressed,
            } => {
                let mut flags = KeyboardFlags::empty();
                flags.set(KeyboardFlags::RELEASE, !pressed);
                flags.set(KeyboardFlags::EXTENDED, extended);
                out.push(FastPathInputEvent::KeyboardEvent(flags, scan_code));
            }
            Input::PointerExtra {
                x,
                y,
                button,
                pressed,
            } => {
                let flag = match button {
                    1 => PointerXFlags::BUTTON1,
                    2 => PointerXFlags::BUTTON2,
                    _ => return,
                };
                out.push(FastPathInputEvent::MouseEventEx(MouseXPdu {
                    flags: flag
                        | if pressed {
                            PointerXFlags::DOWN
                        } else {
                            PointerXFlags::empty()
                        },
                    x_position: x,
                    y_position: y,
                }));
            }
            Input::Key {
                keysym,
                physical_key,
                pressed,
            } => {
                let scan_code = physical_key
                    .and_then(super::keymap::keysym)
                    .and_then(scancode)
                    .or_else(|| scancode(keysym));
                #[cfg(all(windows, debug_assertions))]
                if scan_code.is_none() {
                    super::key_trace::count(super::key_trace::Route::NoScan);
                }
                if let Some((code, extended)) = scan_code {
                    let mut flags = KeyboardFlags::empty();
                    flags.set(KeyboardFlags::RELEASE, !pressed);
                    flags.set(KeyboardFlags::EXTENDED, extended);
                    out.push(FastPathInputEvent::KeyboardEvent(flags, code));
                }
            }
            Input::UnicodeText(ch) => {
                let mut units = [0; 2];
                let units = ch.encode_utf16(&mut units);
                for &unit in units.iter() {
                    out.push(FastPathInputEvent::UnicodeKeyboardEvent(
                        KeyboardFlags::empty(),
                        unit,
                    ));
                }
                for &unit in units.iter().rev() {
                    out.push(FastPathInputEvent::UnicodeKeyboardEvent(
                        KeyboardFlags::RELEASE,
                        unit,
                    ));
                }
            }
            Input::Pointer { x, y, buttons } => {
                let mut add = |flags, units| {
                    out.push(FastPathInputEvent::MouseEvent(MousePdu {
                        flags,
                        number_of_wheel_rotation_units: units,
                        x_position: x,
                        y_position: y,
                    }));
                };
                if self.position.replace((x, y)) != Some((x, y)) {
                    add(PointerFlags::MOVE, 0);
                }
                let changed = buttons ^ self.buttons;
                for (bit, flags) in [
                    (1, PointerFlags::LEFT_BUTTON),
                    (2, PointerFlags::MIDDLE_BUTTON_OR_WHEEL),
                    (4, PointerFlags::RIGHT_BUTTON),
                ] {
                    if changed & bit != 0 {
                        add(
                            flags
                                | if buttons & bit != 0 {
                                    PointerFlags::DOWN
                                } else {
                                    PointerFlags::empty()
                                },
                            0,
                        );
                    }
                }
                for (bit, flags, units) in [
                    (8, PointerFlags::VERTICAL_WHEEL, 120),
                    (16, PointerFlags::VERTICAL_WHEEL, -120),
                    (32, PointerFlags::HORIZONTAL_WHEEL, -120),
                    (64, PointerFlags::HORIZONTAL_WHEEL, 120),
                ] {
                    if changed & buttons & bit != 0 {
                        add(flags, units);
                    }
                }
                self.buttons = buttons;
            }
            Input::PointerMove { x, y, .. } => {
                self.position = Some((x, y));
                out.push(FastPathInputEvent::MouseEvent(MousePdu {
                    flags: PointerFlags::MOVE,
                    number_of_wheel_rotation_units: 0,
                    x_position: x,
                    y_position: y,
                }));
            }
        }
    }
}

fn scancode(keysym: u32) -> Option<(u8, bool)> {
    let result = match keysym {
        0xff61 => (0x37, true),
        0xff08 => (0x0e, false),
        0xff09 => (0x0f, false),
        0xff0d => (0x1c, false),
        0xff1b => (0x01, false),
        0xff50 => (0x47, true),
        0xff51 => (0x4b, true),
        0xff52 => (0x48, true),
        0xff53 => (0x4d, true),
        0xff54 => (0x50, true),
        0xff55 => (0x49, true),
        0xff56 => (0x51, true),
        0xff57 => (0x4f, true),
        0xff63 => (0x52, true),
        0xffff => (0x53, true),
        0xffe1 => (0x2a, false),
        0xffe2 => (0x36, false),
        0xffe3 => (0x1d, false),
        0xffe4 => (0x1d, true),
        0xffe9 => (0x38, false),
        0xffea | 0xfe03 => (0x38, true),
        0xffeb => (0x5b, true),
        0xffec => (0x5c, true),
        0xff67 => (0x5d, true),
        0xffbe..=0xffc7 => ((keysym - 0xffbe) as u8 + 0x3b, false),
        0xffc8 => (0x57, false),
        0xffc9 => (0x58, false),
        32 => (0x39, false),
        _ => {
            let ascii = u8::try_from(keysym).ok()?;
            for (keys, shifted, origin) in [
                (&b"1234567890-="[..], &b"!@#$%^&*()_+"[..], 0x02),
                (b"qwertyuiop[]", b"QWERTYUIOP{}", 0x10),
                (b"asdfghjkl;'\x60", b"ASDFGHJKL:\"~", 0x1e),
                (b"zxcvbnm,./", b"ZXCVBNM<>?", 0x2c),
            ] {
                if let Some(index) = keys
                    .iter()
                    .zip(shifted)
                    .position(|(&base, &upper)| ascii == base || ascii == upper)
                {
                    return Some((origin + index as u8, false));
                }
            }
            match ascii {
                b'\\' | b'|' => (0x2b, false),
                _ => return None,
            }
        }
    };
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_motion_is_forwarded_without_changing_button_state() {
        let mut encoder = Encoder::default();
        let mut out = Vec::new();
        encoder.encode(
            Input::Pointer {
                x: 4,
                y: 5,
                buttons: 1,
            },
            &mut out,
        );
        out.clear();
        encoder.encode(
            Input::PointerMove {
                x: 8,
                y: 9,
                buttons: 1,
            },
            &mut out,
        );
        assert_eq!(
            out,
            [FastPathInputEvent::MouseEvent(MousePdu {
                flags: PointerFlags::MOVE,
                number_of_wheel_rotation_units: 0,
                x_position: 8,
                y_position: 9,
            })]
        );
    }

    #[test]
    fn encodes_extended_key_release_and_button_release() {
        let mut encoder = Encoder::default();
        let mut out = Vec::new();
        encoder.encode(
            Input::Key {
                keysym: 0xff51,
                physical_key: None,
                pressed: false,
            },
            &mut out,
        );
        assert_eq!(
            out,
            [FastPathInputEvent::KeyboardEvent(
                KeyboardFlags::EXTENDED | KeyboardFlags::RELEASE,
                0x4b
            )]
        );
        assert_eq!(scancode(b'A'.into()), Some((0x1e, false)));
        assert_eq!(scancode(0xffe2), Some((0x36, false)));
        assert_eq!(scancode(0xffe4), Some((0x1d, true)));
        assert_eq!(scancode(0xffea), Some((0x38, true)));
        assert_eq!(scancode(0xffeb), Some((0x5b, true)));
        assert_eq!(scancode(0xffec), Some((0x5c, true)));
        assert_eq!(scancode(0xff67), Some((0x5d, true)));
        out.clear();
        encoder.encode(
            Input::Key {
                keysym: b'a'.into(),
                physical_key: Some(egui::Key::Q),
                pressed: true,
            },
            &mut out,
        );
        assert_eq!(
            out,
            [FastPathInputEvent::KeyboardEvent(
                KeyboardFlags::empty(),
                0x10
            )]
        );
        out.clear();
        encoder.encode(
            Input::Pointer {
                x: 10,
                y: 12,
                buttons: 1 | 8,
            },
            &mut out,
        );
        encoder.encode(
            Input::Pointer {
                x: 10,
                y: 12,
                buttons: 0,
            },
            &mut out,
        );
        assert_eq!(out.len(), 4);
        assert!(matches!(
            out[3],
            FastPathInputEvent::MouseEvent(MousePdu {
                flags: PointerFlags::LEFT_BUTTON,
                ..
            })
        ));
    }

    #[test]
    fn encodes_super_and_alt_tab_for_remote_keyboard_capture() {
        let mut encoder = Encoder::default();
        let mut out = Vec::new();
        for (keysym, pressed) in [
            (0xffeb, true), // Super down
            (0xffe9, true), // Alt down
            (0xff09, true), // Tab down
            (0xff09, false),
            (0xffe9, false),
            (0xffeb, false),
        ] {
            encoder.encode(
                Input::Key {
                    keysym,
                    physical_key: None,
                    pressed,
                },
                &mut out,
            );
        }
        assert_eq!(
            out,
            [
                FastPathInputEvent::KeyboardEvent(KeyboardFlags::EXTENDED, 0x5b),
                FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x38),
                FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x0f),
                FastPathInputEvent::KeyboardEvent(KeyboardFlags::RELEASE, 0x0f),
                FastPathInputEvent::KeyboardEvent(KeyboardFlags::RELEASE, 0x38),
                FastPathInputEvent::KeyboardEvent(
                    KeyboardFlags::EXTENDED | KeyboardFlags::RELEASE,
                    0x5b
                ),
            ]
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn encodes_native_windows_scan_codes_without_keysym_remapping() {
        let mut encoder = Encoder::default();
        let mut out = Vec::new();
        encoder.encode(
            Input::RdpKey {
                scan_code: 0x1d,
                extended: true,
                pressed: true,
            },
            &mut out,
        );
        assert_eq!(
            out,
            [FastPathInputEvent::KeyboardEvent(
                KeyboardFlags::EXTENDED,
                0x1d
            )]
        );
    }

    #[test]
    fn encodes_extended_mouse_button_press_and_release() {
        let mut encoder = Encoder::default();
        let mut out = Vec::new();
        for pressed in [true, false] {
            encoder.encode(
                Input::PointerExtra {
                    x: 12,
                    y: 34,
                    button: 2,
                    pressed,
                },
                &mut out,
            );
        }
        assert_eq!(
            out,
            [
                FastPathInputEvent::MouseEventEx(MouseXPdu {
                    flags: PointerXFlags::BUTTON2 | PointerXFlags::DOWN,
                    x_position: 12,
                    y_position: 34,
                }),
                FastPathInputEvent::MouseEventEx(MouseXPdu {
                    flags: PointerXFlags::BUTTON2,
                    x_position: 12,
                    y_position: 34,
                }),
            ]
        );
    }

    #[test]
    fn encodes_unicode_text_as_balanced_utf16_key_events() {
        let mut encoder = Encoder::default();
        let mut out = Vec::new();
        encoder.encode(Input::UnicodeText('界'), &mut out);
        assert_eq!(
            out,
            [
                FastPathInputEvent::UnicodeKeyboardEvent(KeyboardFlags::empty(), 0x754c),
                FastPathInputEvent::UnicodeKeyboardEvent(KeyboardFlags::RELEASE, 0x754c),
            ]
        );

        out.clear();
        encoder.encode(Input::UnicodeText('😀'), &mut out);
        assert_eq!(
            out,
            [
                FastPathInputEvent::UnicodeKeyboardEvent(KeyboardFlags::empty(), 0xd83d),
                FastPathInputEvent::UnicodeKeyboardEvent(KeyboardFlags::empty(), 0xde00),
                FastPathInputEvent::UnicodeKeyboardEvent(KeyboardFlags::RELEASE, 0xde00),
                FastPathInputEvent::UnicodeKeyboardEvent(KeyboardFlags::RELEASE, 0xd83d),
            ]
        );
    }
}
