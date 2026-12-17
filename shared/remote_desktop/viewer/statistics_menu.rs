impl Viewer {
    fn show_statistics_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, frame: &ViewerFrame) {
        ui.add_enabled_ui(frame.connected, |ui| {
            let stats = ui.scope(|ui| {
                ui.spacing_mut().interact_size = egui::vec2(30.0, 28.0);
                ui.spacing_mut().button_padding = egui::vec2(6.0, 5.0);
                ui.menu_button(toolbar_icon_text(crate::lucide::INFO), |ui| {
                    ui.set_min_width(360.0);
                    ui.label(self.protocol.label());
                    ui.label(&frame.status);
                    let ssh_audio = self.connection.as_ref().and_then(|connection| {
                        let connection = connection.lock().unwrap();
                        connection.audio_status.as_ref().map(|status| *status.lock().unwrap())
                    });
                    if let Some(status) = ssh_audio {
                        ui.label(format!("Audio  {status}"));
                    } else if self.protocol == DesktopProtocol::Rdp {
                        ui.label(format!("Audio  {}", frame.rdp_playback_status.label()));
                    }
                    if let Some(texture) = &self.texture {
                        let [width, height] = texture.size();
                        ui.label(format!("Remote resolution  {width} × {height}"));
                    }
                    if let Some(since) = frame.connected_since {
                        let seconds = since.elapsed().as_secs();
                        ui.label(format!(
                            "Session time  {}:{:02}",
                            seconds / 60,
                            seconds % 60
                        ));
                        let elapsed = since.elapsed().as_secs_f64();
                        if elapsed >= 1.0 {
                            let kbps = frame.received_bytes as f64 * 8.0 / elapsed / 1000.0;
                            ui.label(format!("Average protocol receive rate  {kbps:.1} kbps"));
                        }
                        let now = Instant::now();
                        if self.receive_sample.map_or(true, |(sampled_at, _)| {
                            sampled_at.elapsed() >= Duration::from_secs(1)
                        }) {
                            if let Some((sampled_at, previous_bytes)) = self.receive_sample {
                                self.receive_kbps = receive_kilobits_per_second(
                                    previous_bytes,
                                    frame.received_bytes,
                                    sampled_at.elapsed(),
                                );
                            }
                            self.receive_sample = Some((now, frame.received_bytes));
                        }
                        ui.label(format!("Live receive rate  {:.1} kbps", self.receive_kbps));
                        ctx.request_repaint_after(Duration::from_secs(1));
                    }
                    if self.show_update_rate {
                        ui.label(format!(
                            "Live FPS  {:.1}",
                            self.live_fps
                        ));
                        ui.label(format!(
                            "Texture uploads/s  {:.1}",
                            self.texture_uploads_per_second
                        ));
                    }
                })
            }).inner;
            toolbar_tip(stats.response, "Connection statistics");
        });
    }
}

fn receive_kilobits_per_second(previous: u64, current: u64, elapsed: Duration) -> f64 {
    if elapsed.is_zero() {
        0.0
    } else {
        current.saturating_sub(previous) as f64 * 8.0 / elapsed.as_secs_f64() / 1000.0
    }
}

#[cfg(test)]
#[test]
fn live_receive_rate_uses_the_latest_interval() {
    assert_eq!(
        receive_kilobits_per_second(1_000, 2_000, Duration::from_secs(2)),
        4.0
    );
    assert_eq!(
        receive_kilobits_per_second(2_000, 1_000, Duration::from_secs(1)),
        0.0
    );
    assert_eq!(receive_kilobits_per_second(0, 1, Duration::ZERO), 0.0);
}
