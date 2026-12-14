const VIEWER_SHORTCUTS: &[(&str, &[u32])] = &[
    ("Ctrl+Alt+Del", &[0xffe3, 0xffe9, 0xffff]),
    ("Alt+Tab", &[0xffe9, 0xff09]),
    ("Alt+F4", &[0xffe9, 0xffc1]),
    ("Super / Windows key", &[0xffeb]),
    ("Super+Tab", &[0xffeb, 0xff09]),
    ("Win+L", &[0xffeb, b'l' as u32]),
    ("Win+D", &[0xffeb, b'd' as u32]),
    ("Ctrl+Shift+Esc", &[0xffe3, 0xffe1, 0xff1b]),
    ("Print Screen", &[0xff61]),
    ("Escape", &[0xff1b]),
    ("Ctrl+C", &[0xffe3, b'c' as u32]),
    ("Ctrl+V", &[0xffe3, b'v' as u32]),
    ("Ctrl+Shift+C", &[0xffe3, 0xffe1, b'c' as u32]),
    ("Ctrl+Shift+V", &[0xffe3, 0xffe1, b'v' as u32]),
];

impl Viewer {
    fn send_keys(&mut self, keys: &[u32]) {
        let Some(connection) = &self.connection else {
            return;
        };
        let keyboard_capture = self.capture.keyboard_capture();
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        self.native_keyboard.take();
        let connection = connection.lock().unwrap();
        if !connection.connected || self.view_only {
            return;
        }
        self.capture.release(|event| connection.send_input(event));
        for (keysym, pressed) in key_sequence(keys) {
            connection.send_input(Input::Key {
                keysym,
                physical_key: None,
                pressed,
            });
        }
        self.capture.set_keyboard_capture(keyboard_capture, |_| {});
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            self.native_keyboard_attempted = false;
            self.keyboard_capture_feedback = None;
        }
    }

    fn send_keys_window(&mut self, ctx: &egui::Context) {
        if !self.show_send_keys {
            return;
        }
        let mut open = self.show_send_keys;
        let mut selected: Option<Vec<u32>> = None;
        egui::Window::new("Send keys")
            .id(egui::Id::new("remote_send_keys_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                for &(label, keys) in VIEWER_SHORTCUTS {
                    if ui.button(label).clicked() {
                        selected = Some(keys.to_vec());
                    }
                }
                ui.menu_button("Function keys", |ui| {
                    for number in 1..=12 {
                        if ui.button(format!("F{number}")).clicked() {
                            selected = Some(vec![0xffbd + number]);
                            ui.close_menu();
                        }
                    }
                });
            });
        self.show_send_keys = open;
        if let Some(keys) = selected {
            self.send_keys(&keys);
        }
    }
}

fn key_sequence(keys: &[u32]) -> impl Iterator<Item = (u32, bool)> + '_ {
    keys.iter()
        .map(|&key| (key, true))
        .chain(keys.iter().rev().map(|&key| (key, false)))
}

#[cfg(test)]
#[test]
fn shortcut_releases_keys_in_reverse_order() {
    assert_eq!(
        key_sequence(&[0xffe3, 0xffff]).collect::<Vec<_>>(),
        [
            (0xffe3, true),
            (0xffff, true),
            (0xffff, false),
            (0xffe3, false)
        ]
    );
}
