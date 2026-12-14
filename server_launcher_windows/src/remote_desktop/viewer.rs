include!("../../../shared/remote_desktop/viewer.rs");
include!("viewer/clipboard_menu.rs");

struct NativeViewer {
    screenshot_clipboard: Option<super::screenshot::ClipboardOwner>,
}

fn native_viewport(title: &str, _: &crate::theme::ThemePalette) -> (egui::ViewportBuilder, NativeViewer) {
    let viewport = egui::ViewportBuilder::default().with_title(title);
    (viewport, NativeViewer { screenshot_clipboard: None })
}

fn screenshot_copy_error(error: String) -> String {
    format!("Could not copy screenshot: {error}")
}

impl eframe::App for Viewer {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(windows)]
        {
            if ctx.input(|input| input.viewport().close_requested()) {
                self.native_keyboard.take();
                return;
            }
            self.handle_native_shortcuts(ctx);
        }
        if self.closed.load(Ordering::Acquire) {
            #[cfg(windows)]
            self.native_keyboard.take();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.focus.swap(false, Ordering::AcqRel) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.update_content(ctx);
    }
}

fn toolbar_screen(ctx: &egui::Context) -> egui::Rect {
    ctx.screen_rect()
}

fn clipboard_focused(ctx: &egui::Context) -> bool {
    viewer_has_focus(ctx)
}

impl Viewer {
    fn after_canvas(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "linux")]
        self.handle_native_shortcuts(ctx);
        self.send_keys_window(ctx);
    }

    fn keyboard_toolbar(&mut self, ui: &mut egui::Ui, connected: bool) {
        ui.add_enabled_ui(connected && !self.view_only, |ui| {
            #[cfg(windows)]
            {
                let active = self.windows_system_keys && self.native_keyboard.as_ref().is_some_and(|hook| hook.is_active());
                let failed = self.windows_system_keys && self.keyboard_capture_feedback.is_some();
                let tip = if failed {
                    "Retry Windows system-key capture".to_owned()
                } else if active {
                    format!("Windows system keys are sent to the remote session. Release with Ctrl+Alt+Shift+F{}.", self.windows_capture_release_key)
                } else if self.windows_system_keys {
                    "Windows system-key capture is armed. Click to turn it off.".to_owned()
                } else {
                    "Send Windows system keys to remote session".to_owned()
                };
                if toolbar_toggle_button(ui, crate::lucide::KEYBOARD, &tip, active, true).clicked() {
                    self.windows_system_keys = failed || !self.windows_system_keys;
                    if self.windows_system_keys {
                        self.capture.set_keyboard_capture(true, |_| {});
                    }
                    self.native_keyboard.take();
                    self.native_keyboard_attempted = false;
                    self.keyboard_capture_feedback = None;
                }
            }
            #[cfg(not(windows))]
            {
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
            }
            if let Some(feedback) = &self.keyboard_capture_feedback {
                ui.label(feedback);
            }
        });
    }
}
