use super::{
    credentials::DesktopProtocol,
    framebuffer::{Framebuffer, Region},
    input::Capture,
    profile::{Clipboard, RdpFramePainting, RdpPainting, Resolution, Scaling},
    vnc::{Connection, Input},
};
use crate::{config::ConfigFile, theme::{CompactTooltip, ThemeMode}};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

include!("viewer/launch.rs");
include!("viewer/connection.rs");
include!("viewer/certificate.rs");
include!("viewer/vnc_warning.rs");
include!("viewer/password_retry.rs");
include!("viewer/frame.rs");
include!("viewer/clipboard.rs");
include!("viewer/clipboard_menu.rs");
include!("viewer/clipboard_popup.rs");
#[cfg(test)]
mod clipboard_popup_ui_tests {
    include!("viewer/clipboard_popup_ui_tests.rs");
}
include!("viewer/toolbar.rs");
include!("viewer/statistics_menu.rs");
include!("viewer/resolution_menu.rs");
include!("viewer/capture_controls.rs");
include!("viewer/send_keys.rs");
include!("viewer/send_keys_menu.rs");
include!("viewer/notifications.rs");
include!("viewer/file_transfer.rs");
include!("viewer/recording_result.rs");
include!("viewer/screenshot_result.rs");
include!("viewer/connection_overlay.rs");
include!("viewer/canvas.rs");
include!("viewer_input.rs");

impl Drop for Viewer {
    fn drop(&mut self) {
        #[cfg(any(windows, target_os = "linux"))]
        self.native_keyboard.take();
        if let Some(connection) = &self.connection {
            connection.lock().unwrap().stop();
        }
    }
}

impl Viewer {
    fn update_content(&mut self, ctx: &egui::Context) {
        if self.dynamic_resize && self.last_window_size.is_none() {
            ctx.request_repaint();
        } else if self.connection.is_none() && !self.confirm_unencrypted_vnc {
            self.connection = self.start_connection(ConnectionAttempt::Fresh, ctx);
        }
        if self.show_certificate_prompt(ctx) {
            return;
        }
        if self.confirm_unencrypted_vnc {
            self.show_vnc_warning(ctx);
            return;
        }

        let mut frame = self.read_viewer_frame(ctx);
        let connected = frame.connected;
        let status = &frame.status;
        let finished = frame.finished;
        let password_retry = frame.password_retry;
        #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
        if super::rdp::launch_fixture::active() && self.connection_source.legacy_path().is_none()
            && self.drive_protected_fixture(ctx, password_retry, finished, status) {
            return;
        }
        let remote_clipboard_revision = frame.remote_clipboard_offer.0;
        if self.connection.is_some() && self.last_logged_status.as_deref() != Some(status) {
            self.last_logged_status = Some(status.clone());
            if finished && !matches!(status.as_str(), "Session ended" | "Disconnected") {
                eprintln!("{}: {status}", self.protocol.label());
            } else {
                println!("{}: {status}", self.protocol.label());
            }
        }
        if finished
            && !connected
            && status != "Session ended"
            && status != "Disconnected"
            && self.last_connection_error.as_deref() != Some(status)
        {
            self.last_connection_error = Some(status.clone());
            self.connection_error_notice = Some((Instant::now(), status.clone()));
        }
        #[cfg(windows)]
        self.sync_native_keyboard_capture(ctx, self.windows_viewer_has_keyboard_focus(ctx), connected);
        #[cfg(target_os = "linux")]
        self.sync_native_keyboard_capture(ctx, viewer_has_focus(ctx), connected);
        if self.clipboard_remote_prompt_revision != remote_clipboard_revision {
            self.clipboard_remote_prompt_revision = remote_clipboard_revision;
            self.clipboard_prompt_dismissed = false;
        }
        if let Some(result) = frame.clipboard_file_download.take() {
            self.transfer_result = Some(Ok(result));
        }
        if should_close_after_failure(self.close_on_failure, finished, connected) && !password_retry
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if password_retry {
            self.texture = None;
            self.vnc_cursor_texture = None;
        }
        if self.show_vnc_cursor {
            if let Some((image, _, _, revision)) = &frame.remote_cursor {
                if self.vnc_cursor_revision != *revision {
                    self.vnc_cursor_revision = *revision;
                    self.vnc_cursor_texture = Some(ctx.load_texture(
                        "remote-vnc-cursor",
                        (**image).clone(),
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }
        } else if self.protocol == DesktopProtocol::Vnc {
            self.vnc_cursor_texture = None;
        }
        let x11_display = self.sync_clipboard(ctx, connected, frame.connected_since);
        if self.screenshot_queued {
            if connected {
                self.take_screenshot(ctx);
            } else {
                self.screenshot_queued = false;
                self.screenshot_result = Some(Err(
                    "Session ended before the screenshot was captured.".into(),
                ));
            }
        }
        if !connected {
            self.capture = Capture::new(self.left_handed_mouse, self.disable_smooth_scrolling);
        }
        self.present_frame(ctx, &mut frame);
        let toolbar = self.show_toolbar(ctx, &frame, x11_display);
        self.show_viewer_notices(ctx);
        let transfer_overlay = self.show_file_transfer(ctx, &frame, &toolbar);
        self.show_recording_result(ctx);
        if toolbar.reload {
            self.reconnect(ctx);
            return;
        }
        let resizing = self.resize_deadline.is_some();
        self.show_connection_overlay(ctx, &frame, resizing);
        self.screenshot_notification(ctx);
        self.show_canvas(ctx, &frame, resizing, transfer_overlay);
    }
}

#[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
impl Viewer {
    fn drive_protected_fixture(&mut self, ctx: &egui::Context, retry: bool, finished: bool, status: &str) -> bool {
        use super::rdp::launch_fixture::{event, INERT, STOP};
        if self.fixture_phase == 0 && retry {
            self.fixture_phase = 1;
            event("retry");
            self.password_entry = Zeroizing::new(INERT.into());
            self.retry_session_login(ctx);
            return true;
        }
        if !finished || self.fixture_phase >= 3 { return false; }
        if status == STOP && self.fixture_phase == 1 {
            self.fixture_phase = 2;
            event("reconnect");
            self.reconnect(ctx);
            return true;
        }
        self.fixture_phase = 3;
        if status == STOP { event("done"); }
        else if status.contains("certificate changed") { event("mismatch"); }
        else if status.contains("Protected direct RDP trust is unavailable") { event("stale"); }
        else if status == "The protected RDP certificate was not saved." { event("declined"); }
        else { event("failure"); }
        false
    }
}
