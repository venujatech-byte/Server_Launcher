include!("../../../shared/remote_desktop/viewer.rs");

struct NativeViewer {
    window_title: String,
    titlebar_palette: crate::theme::ThemePalette,
    screenshot_clipboard: Option<arboard::Clipboard>,
}

fn native_viewport(title: &str, palette: &crate::theme::ThemePalette) -> (egui::ViewportBuilder, NativeViewer) {
    let viewport = egui::ViewportBuilder::default().with_title(title).with_decorations(false);
    let native = NativeViewer {
        window_title: title.to_owned(),
        titlebar_palette: palette.clone(),
        screenshot_clipboard: None,
    };
    (viewport, native)
}

fn screenshot_copy_error(_: arboard::Error) -> String {
    "Screenshot clipboard unavailable".into()
}

impl eframe::App for Viewer {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.closed.load(Ordering::Acquire) {
            #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
            if super::rdp::launch_fixture::active() && self.connection_source.legacy_path().is_none() {
                super::rdp::launch_fixture::event("eof");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.focus.swap(false, Ordering::AcqRel) {
            #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
            if super::rdp::launch_fixture::active() && self.connection_source.legacy_path().is_none() {
                super::rdp::launch_fixture::event("focus");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if !self.fullscreen {
            crate::app::render_titlebar(ctx, &self.native.window_title, &self.native.titlebar_palette);
        }
        self.update_content(ctx);
    }
}

fn toolbar_screen(ctx: &egui::Context) -> egui::Rect {
    ctx.available_rect()
}

fn clipboard_focused(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.focused)
}

impl Viewer {
    fn after_canvas(&mut self, ctx: &egui::Context) {
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        self.handle_native_shortcuts(ctx);
        self.send_keys_window(ctx);
    }

    fn keyboard_toolbar(&mut self, ui: &mut egui::Ui, connected: bool) {
        ui.add_enabled_ui(connected && !self.view_only, |ui| {
            let keyboard_capture = self.capture.keyboard_capture();
            if toolbar_toggle_button(
                ui,
                crate::lucide::KEYBOARD,
                if keyboard_capture {
                    "Keyboard input is captured by the remote viewer"
                } else {
                    "Capture keyboard input for the remote viewer"
                },
                keyboard_capture,
                true,
            )
            .clicked()
            {
                if let Some(connection) = &self.connection {
                    let enable = !keyboard_capture;
                    let connection_handle = connection.clone();
                    let connection = connection_handle.lock().unwrap();
                    self.capture.set_keyboard_capture(enable, |event| {
                        connection.send_input(event)
                    });
                    drop(connection);
                    #[cfg(target_os = "linux")]
                    {
                        self.native_keyboard = None;
                        self.native_keyboard_attempted = false;
                        self.keyboard_capture_feedback = None;
                    }
                    #[cfg(target_os = "windows")]
                    {
                        self.native_keyboard = None;
                        self.native_keyboard_attempted = false;
                        self.keyboard_capture_feedback = None;
                    }
                    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                    {
                        self.keyboard_capture_feedback = enable.then(|| {
                            "System shortcuts may stay local; use Send keys to forward them."
                                .into()
                        });
                    }
                }
            }
            if let Some(feedback) = &self.keyboard_capture_feedback {
                ui.label(feedback);
            }
        });
    }
}
