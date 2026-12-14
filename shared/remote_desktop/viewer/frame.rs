#[derive(Default)]
struct ViewerFrame {
    updates: Vec<super::framebuffer::Update>,
    status: String,
    connected: bool,
    reconnect_at: Option<Instant>,
    finished: bool,
    password_retry: bool,
    connected_since: Option<Instant>,
    received_bytes: u64,
    sent_bytes: u64,
    remote_cursor: Option<(Arc<egui::ColorImage>, [usize; 2], Option<[usize; 2]>, u64)>,
    remote_clipboard_offer: (u64, usize),
    clipboard_file_download_progress: Option<super::rdp_clipboard::RemoteDownloadProgress>,
    clipboard_file_download: Option<String>,
    rdp_playback_status: super::rdp::PlaybackStatus,
}

impl Viewer {
    fn read_viewer_frame(&mut self, ctx: &egui::Context) -> ViewerFrame {
        if let Some(connection) = &self.connection {
            let mut connection = connection.lock().unwrap();
            if connection.clipboard_sent.swap(false, Ordering::Relaxed) {
                self.clipboard_notice = Some((Instant::now(), "Clipboard sent".into()));
            }
            if connection
                .clipboard_unsupported
                .swap(false, Ordering::Relaxed)
            {
                self.clipboard_notice = Some((
                    Instant::now(),
                    "Classic VNC supports Latin-1 text only; images are unsupported".into(),
                ));
            }
            if std::mem::take(&mut connection.clipboard_too_large) {
                self.clipboard_notice =
                    Some((Instant::now(), "Clipboard exceeds the 1 MiB limit".into()));
            }
            if let Some(text) = connection.clipboard_text.take() {
                if let Some(clipboard) = &self.clipboard_sync {
                    clipboard.set_remote_text(text);
                } else {
                    self.clipboard_notice = Some((Instant::now(), "Clipboard received".into()));
                    ctx.copy_text(text);
                }
            }
            if let Some(image) = connection.clipboard_image.take().filter(|_| self.receive_clipboard && self.send_clipboard_images) {
                if let Some(clipboard) = &self.clipboard_sync {
                    clipboard.set_remote_image(image);
                }
            }
            let rdp_playback_status = *connection.rdp_playback_status.lock().unwrap();
            ViewerFrame {
                updates: if connection.receiving_frame {
                    Vec::new()
                } else if self.protocol == DesktopProtocol::Rdp
                    && self.rdp_frame_painting == RdpFramePainting::FullFrame
                {
                    paint_full_frame(&mut connection.framebuffer)
                } else {
                    connection.framebuffer.take_updates()
                },
                status: connection.status.clone(),
                connected: connection.connected,
                reconnect_at: connection.reconnect_at,
                finished: connection.finished,
                password_retry: connection.password_retry,
                connected_since: connection.connected_since,
                received_bytes: connection.received_bytes.load(Ordering::Relaxed),
                sent_bytes: connection.sent_bytes.load(Ordering::Relaxed),
                remote_cursor: connection.vnc_cursor.as_ref().map(|image| {
                    (
                        image.clone(),
                        connection.vnc_cursor_hotspot,
                        connection.vnc_cursor_position,
                        connection.vnc_cursor_revision,
                    )
                }),
                remote_clipboard_offer: connection.remote_clipboard_offer,
                clipboard_file_download_progress: connection.clipboard_file_download_progress.clone(),
                clipboard_file_download: connection.clipboard_file_download.take(),
                rdp_playback_status,
            }
        } else {
            ViewerFrame {
                updates: self.framebuffer.take_updates(),
                status: self.message.into(),
                ..Default::default()
            }
        }
    }

    fn present_frame(&mut self, ctx: &egui::Context, frame: &mut ViewerFrame) {
        if !frame.updates.is_empty() {
            self.presented_frames = self.presented_frames.wrapping_add(1);
        }
        if frame.connected && self.show_update_rate {
            let (since, previous_rx, previous_tx, frames, uploads) =
                self.traffic_sample.get_or_insert_with(|| {
                    (
                        Instant::now(),
                        frame.received_bytes,
                        frame.sent_bytes,
                        self.presented_frames,
                        self.texture_uploads,
                    )
                });
            let elapsed = since.elapsed();
            let interval = Duration::from_secs(1);
            if elapsed >= interval {
                self.live_fps = updates_per_second(*frames, self.presented_frames, elapsed);
                self.download_bytes_per_second =
                    frame.received_bytes.saturating_sub(*previous_rx) as f64 / elapsed.as_secs_f64();
                self.upload_bytes_per_second =
                    frame.sent_bytes.saturating_sub(*previous_tx) as f64 / elapsed.as_secs_f64();
                self.texture_uploads_per_second =
                    updates_per_second(*uploads, self.texture_uploads, elapsed);
                self.traffic_sample = Some((
                    Instant::now(),
                    frame.received_bytes,
                    frame.sent_bytes,
                    self.presented_frames,
                    self.texture_uploads,
                ));
                ctx.request_repaint_after(interval);
            } else {
                ctx.request_repaint_after(interval - elapsed);
            }
        } else {
            self.traffic_sample = None;
            self.texture_uploads_per_second = 0.0;
            self.download_bytes_per_second = 0.0;
            self.upload_bytes_per_second = 0.0;
            self.live_fps = 0.0;
        }
        let texture_options =
            if self.protocol == DesktopProtocol::Rdp && self.rdp_painting == RdpPainting::Fast {
                egui::TextureOptions::NEAREST
            } else {
                egui::TextureOptions::LINEAR
            };
        self.texture_uploads = self.texture_uploads.wrapping_add(frame.updates.len() as u64);
        for update in std::mem::take(&mut frame.updates) {
            match self.texture.as_mut() {
                Some(texture) if !update.resized => {
                    texture.set_partial(update.origin, update.image, texture_options);
                }
                Some(texture) => texture.set(update.image, texture_options),
                None => {
                    self.texture =
                        Some(ctx.load_texture("remote-frame", update.image, texture_options));
                }
            }
        }
    }
}

fn updates_per_second(previous: u64, current: u64, elapsed: Duration) -> f64 {
    if elapsed.is_zero() {
        0.0
    } else {
        current.saturating_sub(previous) as f64 / elapsed.as_secs_f64()
    }
}

fn paint_full_frame(framebuffer: &mut Framebuffer) -> Vec<super::framebuffer::Update> {
    framebuffer.take_full_update().into_iter().collect()
}

#[cfg(test)]
#[test]
fn full_frame_painting_combines_damage_into_one_complete_image() {
    let mut framebuffer = Framebuffer::default();
    framebuffer.resize([2, 1]).unwrap();
    let _ = framebuffer.take_updates();
    framebuffer
        .write_rgba(
            Region {
                origin: [1, 0],
                size: [1, 1],
            },
            &[12, 34, 56, 255],
        )
        .unwrap();
    let update = framebuffer.take_full_update().unwrap();
    assert!(framebuffer.take_full_update().is_none());
    assert_eq!(update.origin, [0, 0]);
    assert_eq!(update.image.size, [2, 1]);
    assert_eq!(
        update.image.pixels[1],
        egui::Color32::from_rgb(12, 34, 56)
    );
}

#[cfg(test)]
#[test]
fn update_rate_uses_presented_frames() {
    assert_eq!(updates_per_second(10, 16, Duration::from_secs(2)), 3.0);
    assert_eq!(updates_per_second(16, 2, Duration::from_secs(1)), 0.0);
    assert_eq!(updates_per_second(1, 2, Duration::ZERO), 0.0);
}
