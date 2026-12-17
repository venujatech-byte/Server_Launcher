fn outbound_images_enabled(images: bool, send: bool, view_only: bool) -> bool {
    images && send && !view_only
}

impl Viewer {
    fn sync_outgoing_images(&self) {
        if let Some(clipboard) = &self.clipboard_sync {
            clipboard.set_send_images(outbound_images_enabled(
                self.send_clipboard_images, self.send_clipboard, self.view_only,
            ));
        }
    }

    fn sync_incoming_images(&self) -> Option<std::sync::Arc<std::sync::atomic::AtomicBool>> {
        let enabled = self.receive_clipboard && self.send_clipboard_images;
        if !enabled {
            if let Some(clipboard) = &self.clipboard_sync {
                clipboard.discard_remote_image();
            }
        }
        let gate = self.connection.as_ref()?.lock().unwrap().clipboard_images_enabled.clone();
        gate.store(enabled, Ordering::Release);
        Some(gate)
    }

    fn sync_clipboard(&mut self, ctx: &egui::Context, connected: bool, connected_since: Option<Instant>) -> Option<u16> {
        if !connected || self.view_only {
            self.clipboard_upload_offer.clear();
        }
        if connected && self.protocol == DesktopProtocol::Rdp {
            if let (Some(sync), Some(since)) = (&mut self.clipboard_sync, connected_since) {
                sync.observe_rdp_session(since);
            }
        }
        let incoming_gate = self.sync_incoming_images();
        let x11_display = self.session_host.as_ref().and_then(|host| match self.protocol {
            DesktopProtocol::Vnc => host.vnc.as_ref()?.clipboard_display(),
            DesktopProtocol::Rdp => {
                let profile = host.rdp.as_ref()?;
                (profile.gateway.trim().is_empty() && (profile.same_username_as_ssh || profile.username.trim() == host.user.trim()))
                    .then(|| self.rdp_clipboard_display.or(profile.clipboard_x11_display)).flatten()
            }
        });
        if self.protocol == DesktopProtocol::Vnc || x11_display.is_some() {
            let rdp = self.protocol == DesktopProtocol::Rdp;
            let active = connected && (self.send_clipboard_images || (!rdp && self.receive_clipboard));
            if !active || self.vnc_clipboard.as_ref().is_some_and(|(started, _)| Some(*started) != connected_since) {
                self.vnc_clipboard = None;
                self.vnc_photo_revision = None;
            }
            if active && self.vnc_clipboard.is_none() {
                if let (Some(host), Some(started), Some(gate)) = (&self.session_host, connected_since, incoming_gate.as_ref()) {
                    if let Some(display) = x11_display {
                        match super::vnc_clipboard::VncClipboard::start(
                            host.clone(), display, rdp, !rdp && self.receive_clipboard, gate.clone(), self.clipboard_image_limit_bytes, ctx.clone(),
                        ) {
                            Ok(clipboard) => self.vnc_clipboard = Some((started, clipboard)),
                            Err(error) => {
                                self.send_clipboard_images = false;
                                if let Some(clipboard) = &self.clipboard_sync {
                                    clipboard.set_send_images(false);
                                }
                                self.clipboard_notice = Some((Instant::now(), error.into()));
                            }
                        }
                    }
                }
            }
            if let Some((_, remote)) = &self.vnc_clipboard {
                if let (Some(paths), Some(connection)) = (remote.take_files(), &self.connection) {
                    if connection.lock().unwrap().set_remote_clipboard_paths(paths) {
                        ctx.request_repaint();
                    }
                }
                let incoming = self.receive_clipboard && self.send_clipboard_images;
                let image = remote.receive();
                let result = remote.photo_result();
                if incoming {
                    let offer = self.connection.as_ref().and_then(|connection| {
                        let connection = connection.lock().unwrap();
                        let [path] = connection.remote_clipboard_paths.as_slice() else { return None };
                        super::clipboard_image::photo_format(std::path::Path::new(path))?;
                        Some((connection.remote_clipboard_offer.0, path.clone()))
                    });
                    if let Some((revision, path)) = &offer {
                        if self.vnc_photo_revision != Some(*revision) {
                            self.vnc_photo_revision = Some(*revision);
                            remote.request_photo(*revision, path.clone());
                        }
                    }
                    if let Some(clipboard) = &self.clipboard_sync {
                        if let Some(image) = image {
                            clipboard.set_remote_image(image);
                        }
                        if let Some((revision, result)) = result {
                            if offer.is_some_and(|(current, _)| current == revision) {
                                match result {
                                    Ok(image) => clipboard.set_remote_image(image),
                                    Err(error) => self.clipboard_notice = Some((Instant::now(), error)),
                                }
                            }
                        }
                    }
                } else {
                    self.vnc_photo_revision = None;
                }
                if let Some(notice) = remote.notice() {
                    self.clipboard_notice = Some((Instant::now(), notice));
                }
            }
        }
        if let Some(clipboard) = &self.clipboard_sync {
            if let Some(paths) = clipboard.take_pending_files() {
                if connected && self.send_clipboard && !self.view_only {
                    if self.clipboard_upload_offer != paths {
                        self.clipboard_upload_offer = paths;
                        self.clipboard_prompt_dismissed = false;
                    }
                }
            }
            clipboard.set_focused(connected && clipboard_focused(ctx));
            if !connected || !self.receive_clipboard || !self.send_clipboard_images {
                clipboard.take_image_written();
                self.clipboard_image_written = None;
            } else if let Some(written) = clipboard.take_image_written() {
                self.clipboard_image_written = Some(written);
            }
            if let Some(notice) = clipboard.take_notice() {
                self.clipboard_notice = Some((Instant::now(), notice.into()));
            }
            if connected && self.send_clipboard && !self.view_only {
                if let Some(connection) = &self.connection {
                    if let Some(pending) = clipboard.take_pending() {
                        let event = match pending {
                            super::clipboard_sync::PendingClipboard::Text(text) => Some(Input::ClipboardText(text)),
                            super::clipboard_sync::PendingClipboard::Image(image, Some(epoch))
                                if self.rdp_options.image_send_gate.accepts(epoch) => {
                                if let Some((_, remote)) = &self.vnc_clipboard {
                                    remote.send(image);
                                    None
                                } else if self.protocol == DesktopProtocol::Rdp {
                                    Some(Input::ClipboardImage(image, epoch))
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let Some(event) = event {
                            connection.lock().unwrap().send_input(event);
                        }
                    }
                }
            }
        }
        x11_display
    }
}

fn parse_clipboard_display(value: &str) -> Option<u16> {
    let value = value.trim();
    let display = value.strip_prefix(':').unwrap_or(value);
    let number = display.strip_suffix(".0").unwrap_or(display);
    number.parse::<u16>().ok().filter(|number| *number <= 999)
}

#[test]
fn clipboard_display_accepts_a_local_x11_display() {
    assert_eq!(parse_clipboard_display(" :12.0 "), Some(12));
    assert_eq!(parse_clipboard_display("other-host:12"), None);
    assert_eq!(parse_clipboard_display(":1000"), None);
}

#[test]
fn outbound_images_follow_view_only_and_clipboard_direction() {
    let toggle = [true, false, true];
    assert_eq!(toggle.map(|view| outbound_images_enabled(true, true, view)), [false, true, false]);
    for view in [false, true] {
        assert!(!outbound_images_enabled(false, true, view));
        assert!(!outbound_images_enabled(true, false, view));
        assert!(!outbound_images_enabled(false, false, view));
    }
}
