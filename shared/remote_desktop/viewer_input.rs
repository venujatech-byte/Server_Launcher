fn clipboard_policy(
    host: Option<&crate::config::SshRemoteHost>,
    protocol: DesktopProtocol,
    default_images: bool,
) -> (bool, bool, bool) {
    let (direction, native_rdp) = match protocol {
        DesktopProtocol::Vnc => (host.and_then(|h| h.vnc.as_ref().map(|p| p.clipboard)), false),
        DesktopProtocol::Rdp => {
            let profile = host.and_then(|h| h.rdp.as_ref());
            (profile.map(|p| p.clipboard), profile.is_some_and(|p| p.clipboard_x11_display.is_none()))
        }
    };
    (
        matches!(direction, Some(Clipboard::Both | Clipboard::LocalToRemote)),
        matches!(direction, Some(Clipboard::Both | Clipboard::RemoteToLocal)),
        native_rdp && default_images,
    )
}

impl Viewer {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    fn handle_native_shortcuts(&mut self, ctx: &egui::Context) {
        while let Ok(shortcut) = self.native_shortcut_rx.try_recv() {
            match shortcut {
                super::input::HostShortcut::Fullscreen => {
                    self.fullscreen = !self.fullscreen;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
                }
                super::input::HostShortcut::Screenshot => self.take_screenshot(ctx),
                super::input::HostShortcut::Recording => self.toggle_recording(ctx),
                super::input::HostShortcut::Disconnect => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                super::input::HostShortcut::SendKeys => self.show_send_keys = true,
                #[cfg(windows)]
                super::input::HostShortcut::ReleaseCapture => {
                    self.windows_system_keys = false;
                    self.native_keyboard.take();
                    if let Some(connection) = &self.connection {
                        let connection = connection.lock().unwrap();
                        self.capture.set_keyboard_capture(false, |event| connection.send_input(event));
                    }
                }
            }
        }
    }

    fn send_input(
        &mut self,
        ctx: &egui::Context,
        canvas: egui::Rect,
        clip: egui::Rect,
        size: [usize; 2],
        transfer_overlay: Option<egui::Rect>,
    ) {
        let Some(connection) = &self.connection else {
            #[cfg(target_os = "linux")]
            {
                self.native_keyboard.take();
                self.native_keyboard_attempted = false;
            }
            #[cfg(target_os = "windows")]
            {
                self.native_keyboard.take();
                self.native_keyboard_attempted = false;
            }
            return;
        };
        let connection = connection.lock().unwrap();
        if !connection.connected || self.view_only {
            #[cfg(windows)]
            self.capture.release_inputs(|event| connection.send_input(event));
            #[cfg(not(windows))]
            self.capture.release(|event| connection.send_input(event));
            return;
        }
        #[cfg(windows)]
        if ctx.input(|input| input.pointer.primary_pressed() && input.pointer.interact_pos()
            .is_some_and(|pos| canvas.intersect(clip).contains(pos)
                && !transfer_overlay.is_some_and(|overlay| overlay.contains(pos))))
            && !ctx.memory(|memory| memory.any_popup_open())
        {
            if let Some(id) = ctx.memory(|memory| memory.focused()) {
                ctx.memory_mut(|memory| memory.surrender_focus(id));
            }
        }
        #[cfg(windows)]
        let focused = self.windows_viewer_has_keyboard_focus(ctx);
        #[cfg(not(windows))]
        let focused = viewer_has_focus(ctx);
        ctx.input(|input| {
            self.capture.events(
                super::input::events_outside_overlay(
                    &input.events,
                    transfer_overlay,
                    input.pointer.hover_pos(),
                ),
                input.modifiers,
                focused,
                canvas,
                clip,
                size,
                input.pointer.hover_pos(),
                |event| {
                    if self.send_clipboard
                        || !matches!(
                            event,
                            Input::ClipboardText(_)
                                | Input::ClipboardImage(..)
                                | Input::ClipboardFiles(_)
                        )
                    {
                        connection.send_input(event);
                    }
                },
            );
        });
    }

    #[cfg(windows)]
    fn windows_viewer_has_keyboard_focus(&self, ctx: &egui::Context) -> bool {
        viewer_has_focus(ctx)
            && !viewer_text_edit_focused(ctx)
            && !ctx.memory(|memory| memory.any_popup_open())
            && !self.show_send_keys
            && self.remote_upload_picker.is_none()
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    fn sync_native_keyboard_capture(
        &mut self,
        ctx: &egui::Context,
        focused: bool,
        connected: bool,
    ) {
        #[cfg(windows)]
        let connected = connected && focused;
        if !connected || self.view_only || !self.capture.keyboard_capture() {
            #[cfg(windows)]
            let elevated = self.native_keyboard.is_some() && !focused
                && super::windows_keyboard::foreground_is_elevated_above_viewer();
            self.native_keyboard.take();
            self.native_keyboard_attempted = false;
            #[cfg(windows)]
            if elevated {
                self.keyboard_capture_feedback = Some("Keyboard capture paused while an elevated application has focus.".into());
            }
            #[cfg(not(windows))]
            { self.keyboard_capture_feedback = None; }
        } else if focused && self.native_keyboard.is_none() && !self.native_keyboard_attempted {
            if let Some(connection) = &self.connection {
                #[cfg(target_os = "linux")]
                {
                    self.native_keyboard_attempted = true;
                    self.native_keyboard = Some(super::x11_keyboard::NativeKeyboardCapture::start(
                        connection.clone(),
                        ctx.clone(),
                        format!("{} - {}", self.host_name, self.protocol.label()),
                        self.native_shortcut_tx.clone(),
                        self.host_key_enabled,
                    ));
                }
                #[cfg(target_os = "windows")]
                {
                    let input = connection.lock().unwrap().input_handle();
                    if let Some(input) = input {
                        self.keyboard_capture_feedback = None;
                        self.native_keyboard_attempted = true;
                        self.native_keyboard = Some(super::windows_keyboard::NativeKeyboardCapture::start(
                            input,
                            self.protocol,
                            self.windows_system_keys,
                            self.native_shortcut_tx.clone(),
                            self.windows_capture_release_key,
                        ));
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    }
                }
            }
        }
        if let Some(Err(error)) = self
            .native_keyboard
            .as_mut()
            .and_then(|capture| capture.poll_ready())
        {
            self.native_keyboard.take();
            self.keyboard_capture_feedback = Some(format!(
                "System shortcuts may stay local; use Send keys if needed. {error}"
            ));
        }
        #[cfg(windows)]
        {
            if let Some(connection) = &self.connection {
                // A worker exists before it has installed its hook. Keep egui responsible
                // until poll_ready has confirmed installation.
                let hook_owns_modifiers = self.native_keyboard.as_ref().is_some_and(|hook| hook.is_active());
                self.capture.set_native_modifiers(hook_owns_modifiers, |event| connection.lock().unwrap().send_input(event));
            }
            #[cfg(debug_assertions)]
            super::key_trace::report(ctx, focused, self.capture.keyboard_capture() && !self.view_only,
                self.windows_system_keys, match &self.native_keyboard {
                    Some(hook) if hook.is_active() => "ready",
                    Some(_) => "pending",
                    None if self.native_keyboard_attempted => "failed",
                    None => "off",
                });
            if self.native_keyboard.is_some() {
                // Poll the hook's shortcut queue without calling egui from the hook callback.
                ctx.request_repaint_after(std::time::Duration::from_millis(25));
            }
        }
    }

    fn send_loading_keyboard(&mut self, ctx: &egui::Context) {
        let Some(connection) = &self.connection else {
            return;
        };
        let connection = connection.lock().unwrap();
        if !connection.connected || self.view_only {
            return;
        }
        #[cfg(windows)]
        let focused = self.windows_viewer_has_keyboard_focus(ctx);
        #[cfg(not(windows))]
        let focused = viewer_has_focus(ctx);
        ctx.input(|input| {
            self.capture.events(
                &input.events,
                input.modifiers,
                focused,
                egui::Rect::NOTHING,
                egui::Rect::NOTHING,
                [0, 0],
                None,
                |event| {
                    if self.send_clipboard
                        || !matches!(
                            event,
                            Input::ClipboardText(_)
                                | Input::ClipboardImage(..)
                                | Input::ClipboardFiles(_)
                        )
                    {
                        connection.send_input(event);
                    }
                },
            );
        });
    }
}

fn viewer_has_focus(_ctx: &egui::Context) -> bool {
    #[cfg(target_os = "windows")]
    {
        super::windows_keyboard::viewer_has_foreground()
    }
    #[cfg(not(target_os = "windows"))]
    _ctx.input(|input| input.focused)
}

#[cfg(windows)]
fn viewer_text_edit_focused(ctx: &egui::Context) -> bool {
    let focused = ctx.memory(|memory| memory.focused());
    focused.is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}

#[cfg(all(test, windows))]
#[test]
fn toolbar_focus_does_not_count_as_text_input() {
    let ctx = egui::Context::default();
    let toolbar = egui::Id::new("test_toolbar_button");
    ctx.memory_mut(|memory| memory.request_focus(toolbar));
    assert!(!viewer_text_edit_focused(&ctx));

    let edit = egui::Id::new("test_local_text_edit");
    egui::TextEdit::store_state(&ctx, edit, Default::default());
    ctx.memory_mut(|memory| memory.request_focus(edit));
    assert!(viewer_text_edit_focused(&ctx));
}

#[test]
fn clipboard_defaults_are_scoped_to_native_rdp() {
    use DesktopProtocol::{Rdp, Vnc};
    let mut host: crate::config::SshRemoteHost = serde_json::from_str(
        r#"{"id":"test","name":"Test","host":"test.example","rdp":{},"vnc":{}}"#
    ).unwrap();
    assert_eq!(clipboard_policy(Some(&host), Rdp, true), (true, true, true));
    assert_eq!(clipboard_policy(Some(&host), Rdp, false), (true, true, false));
    assert_eq!(clipboard_policy(Some(&host), Vnc, true), (true, true, false));
    host.rdp.as_mut().unwrap().clipboard_x11_display = Some(10);
    assert_eq!(clipboard_policy(Some(&host), Rdp, true), (true, true, false));
    host.rdp.as_mut().unwrap().clipboard = Clipboard::Off;
    assert_eq!(clipboard_policy(Some(&host), Rdp, true), (false, false, false));
    assert_eq!(clipboard_policy(None, Rdp, true), (false, false, false));
}
