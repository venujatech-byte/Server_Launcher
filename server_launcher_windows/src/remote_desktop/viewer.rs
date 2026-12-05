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

const TOOLBAR_BLUE: egui::Color32 = egui::Color32::from_rgb(25, 99, 177);

fn toolbar_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(egui::Color32::from_rgb(17, 19, 23))
        .stroke(egui::Stroke::NONE)
        .rounding(egui::Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
}

fn toolbar_divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 22.0), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), egui::Stroke::new(1.0_f32, egui::Color32::from_gray(57)));
}

fn toolbar_tip(response: egui::Response, text: &str) -> egui::Response {
    let draw = |ui: &mut egui::Ui| {
        ui.set_max_width(235.0);
        ui.label(egui::RichText::new(text).size(11.5));
    };
    response.on_hover_ui(draw).on_disabled_hover_ui(draw)
}

fn toolbar_icon_button(
    ui: &mut egui::Ui,
    icon: &str,
    tooltip: &str,
    enabled: bool,
) -> egui::Response {
    toolbar_tip(ui.add_enabled(
        enabled,
        egui::Button::new(toolbar_icon_text(icon))
            .frame(false)
            .min_size(egui::vec2(32.0, 30.0))
            .rounding(egui::Rounding::same(8.0)),
    ), tooltip)
}

fn toolbar_toggle_button(
    ui: &mut egui::Ui,
    icon: &str,
    tooltip: &str,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    toolbar_tip(ui.add_enabled(
        enabled,
        egui::Button::new(toolbar_icon_text(icon))
            .frame(selected)
            .fill(if selected { TOOLBAR_BLUE } else { egui::Color32::TRANSPARENT })
            .min_size(egui::vec2(32.0, 30.0))
            .rounding(egui::Rounding::same(8.0)),
    ), tooltip)
}

fn toolbar_icon_text(icon: &str) -> egui::RichText {
    egui::RichText::new(icon)
        .family(egui::FontFamily::Proportional)
        .size(17.0)
}

pub(crate) fn run(
    host_id: &str,
    protocol: DesktopProtocol,
    path: &Path,
    theme: &str,
    test_pattern: bool,
) -> eframe::Result<()> {
    let config = ConfigFile::load_from_file(path);
    let show_update_rate = config.remote_desktop.show_live_fps;
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let host_key_enabled = config.remote_desktop.host_key_enabled;
    let screenshot_folder = config.remote_desktop.screenshot_folder.clone();
    let recording_folder = config.remote_desktop.recording_folder.clone();
    let ffmpeg_path = config.remote_desktop.ffmpeg_path.clone();
    let recording_fps = config.remote_desktop.recording_fps;
    let recording_format = config.remote_desktop.recording_format;
    let copy_screenshots_to_clipboard = config.remote_desktop.copy_screenshots_to_clipboard;
    let clipboard_image_limit_bytes =
        usize::from(config.remote_desktop.clipboard_image_limit_mb.clamp(1, 64)) * 1024 * 1024;
    let warn_unencrypted_vnc = config.remote_desktop.warn_unencrypted_vnc;
    let default_scaling = config.remote_desktop.default_scaling;
    let profile = config.ssh_hosts.iter().find(|host| host.id == host_id);
    let name = profile.map_or("Remote Desktop", |host| host.name.as_str());
    let title = format!("{name} - {}", protocol.label());
    let host_name = name.to_owned();
    let message = if profile.is_none() {
        "The saved host could not be loaded. Open the viewer again from its host settings."
    } else {
        "The viewer window is ready. The protocol connection is still being implemented."
    };
    let scaling = profile
        .and_then(|host| match protocol {
            DesktopProtocol::Rdp => host.rdp.as_ref().map(|profile| profile.scaling),
            DesktopProtocol::Vnc => host.vnc.as_ref().map(|profile| profile.scaling),
        })
        .unwrap_or(default_scaling);
    let show_vnc_cursor = profile
        .and_then(|host| host.vnc.as_ref())
        .filter(|_| protocol == DesktopProtocol::Vnc)
        .is_none_or(|profile| profile.show_remote_cursor);
    let rdp_painting = profile
        .and_then(|host| host.rdp.as_ref())
        .filter(|_| protocol == DesktopProtocol::Rdp)
        .map_or(RdpPainting::Smooth, |profile| profile.painting);
    let rdp_frame_painting = profile
        .and_then(|host| host.rdp.as_ref())
        .filter(|_| protocol == DesktopProtocol::Rdp)
        .map_or(RdpFramePainting::Incremental, |profile| {
            profile.frame_painting
        });
    let (left_handed_mouse, disable_smooth_scrolling) = match protocol {
        DesktopProtocol::Rdp => profile
            .and_then(|host| host.rdp.as_ref())
            .map_or((false, false), |profile| {
                (profile.left_handed_mouse, profile.disable_smooth_scrolling)
            }),
        DesktopProtocol::Vnc => profile
            .and_then(|host| host.vnc.as_ref())
            .map_or((false, false), |profile| {
                (false, profile.disable_smooth_scrolling)
            }),
    };
    let viewer_host = profile.filter(|_| !test_pattern).cloned();
    let confirm_unencrypted_vnc = viewer_host
        .as_ref()
        .filter(|_| protocol == DesktopProtocol::Vnc)
        .is_some_and(|host| {
            warn_unencrypted_vnc
                && host.vnc.as_ref().is_some_and(|profile| {
                    !profile.tunnel_via_ssh && super::vnc::needs_unencrypted_warning(&host.host)
                })
        });
    let view_only = viewer_host.as_ref().is_some_and(|host| match protocol {
        DesktopProtocol::Rdp => host.rdp.as_ref().is_some_and(|profile| profile.view_only),
        DesktopProtocol::Vnc => host.vnc.as_ref().is_some_and(|profile| profile.view_only),
    });
    let close_on_failure = viewer_host
        .as_ref()
        .and_then(|host| host.vnc.as_ref())
        .is_some_and(|profile| protocol == DesktopProtocol::Vnc && profile.close_on_failure);
    let dynamic_resize = protocol == DesktopProtocol::Rdp
        && viewer_host
            .as_ref()
            .and_then(|host| host.rdp.as_ref())
            .is_some_and(|profile| {
                profile.resolution == Resolution::FitWindow && !profile.multi_monitor
            });
    let send_clipboard = viewer_host
        .as_ref()
        .and_then(|host| match protocol {
            DesktopProtocol::Vnc => host.vnc.as_ref().map(|profile| profile.clipboard),
            DesktopProtocol::Rdp => host.rdp.as_ref().map(|profile| profile.clipboard),
        })
        .is_some_and(|direction| matches!(direction, Clipboard::Both | Clipboard::LocalToRemote));
    let receive_clipboard = viewer_host
        .as_ref()
        .and_then(|host| match protocol {
            DesktopProtocol::Vnc => host.vnc.as_ref().map(|profile| profile.clipboard),
            DesktopProtocol::Rdp => host.rdp.as_ref().map(|profile| profile.clipboard),
        })
        .is_some_and(|direction| matches!(direction, Clipboard::Both | Clipboard::RemoteToLocal));
    let clipboard_enabled = viewer_host
        .as_ref()
        .and_then(|host| match protocol {
            DesktopProtocol::Vnc => host.vnc.as_ref().map(|profile| profile.clipboard),
            DesktopProtocol::Rdp => host.rdp.as_ref().map(|profile| profile.clipboard),
        })
        .is_some_and(|direction| direction != Clipboard::Off);
    let config_path = path.to_owned();
    let palette = ThemeMode::from_id_str(theme).palette();
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let (native_shortcut_tx, native_shortcut_rx) = mpsc::channel();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([1024.0, 700.0])
            .with_active(true)
            .with_min_inner_size([420.0, 260.0]),
        persist_window: true,
        persistence_path: Some(session_persistence_path(path, host_id, protocol)),
        ..Default::default()
    };
    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(palette.egui_visuals());
            crate::lucide::setup_lucide_font(&cc.egui_ctx);
            let focus = Arc::new(AtomicBool::new(false));
            let closed = Arc::new(AtomicBool::new(false));
            let ctx = cc.egui_ctx.clone();
            let parent_ctx = ctx.clone();
            let request_focus = focus.clone();
            let parent_closed = closed.clone();
            std::thread::spawn(move || {
                let mut input = std::io::stdin().lock();
                let mut command = [0];
                while input.read_exact(&mut command).is_ok() {
                    if command[0] == b'f' {
                        request_focus.store(true, Ordering::Release);
                        parent_ctx.request_repaint();
                    }
                }
                parent_closed.store(true, Ordering::Release);
                parent_ctx.request_repaint();
            });

            let mut framebuffer = Framebuffer::default();
            if test_pattern {
                write_test_pattern(&mut framebuffer).map_err(std::io::Error::other)?;
            }

            let share_images = clipboard_enabled && ctx.data_mut(|data| {
                data.get_persisted::<bool>(egui::Id::new("clipboard_images")).unwrap_or(false)
            });
            Ok(Box::new(Viewer {
                focus,
                closed,
                message,
                framebuffer,
                connection: None,
                clipboard_sync: clipboard_enabled.then(|| {
                    let sync = super::clipboard_sync::ClipboardSync::start(
                        ctx.clone(),
                        send_clipboard,
                        clipboard_image_limit_bytes,
                    );
                    sync.set_send_images(share_images && send_clipboard && !view_only);
                    sync
                }),
                session_host: viewer_host,
                rdp_clipboard_display: None,
                rdp_clipboard_display_entry: String::new(),
                transfer: None,
                transfer_result: None,
                transfer_hidden: false,
                transfer_upload: false,
                config_path,
                screenshot_folder,
                recording_folder,
                ffmpeg_path,
                recording_fps,
                recording_format,
                texture: None,
                connection_backdrop: None,
                vnc_cursor_texture: None,
                vnc_cursor_revision: 0,
                show_vnc_cursor,
                scaling,
                rdp_painting,
                rdp_frame_painting,
                fullscreen: false,
                toolbar_pinned: true,
                toolbar_until: None,
                toolbar_rect: egui::Rect::NOTHING,
                dynamic_resize,
                last_window_size: None,
                resize_deadline: None,
                test_pattern,
                view_only,
                close_on_failure,
                send_clipboard,
                receive_clipboard,
                capture: Capture::new(left_handed_mouse, disable_smooth_scrolling),
                #[cfg(target_os = "linux")]
                native_keyboard: None,
                #[cfg(target_os = "linux")]
                native_keyboard_attempted: false,
                #[cfg(target_os = "windows")]
                native_keyboard: None,
                #[cfg(target_os = "windows")]
                native_keyboard_attempted: false,
                #[cfg(windows)]
                windows_system_keys: config.remote_desktop.send_windows_system_keys,
                #[cfg(windows)]
                windows_capture_release_key: config.remote_desktop.windows_capture_release_function_key.clamp(10, 12),
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                native_shortcut_tx,
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                native_shortcut_rx,
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                host_key_enabled,
                show_send_keys: false,
                keyboard_capture_feedback: None,
                left_handed_mouse,
                disable_smooth_scrolling,
                host_name,
                protocol,
                confirm_unencrypted_vnc,
                clipboard_notice: None,
                send_clipboard_images: share_images,
                clipboard_image_limit_bytes,
                vnc_clipboard: None,
                vnc_photo_revision: None,
                clipboard_upload_offer: Vec::new(),
                clipboard_prompt_dismissed: false,
                clipboard_remote_prompt_revision: 0,
                remote_upload_picker: None,
                pending_upload_paths: None,
                connection_error_notice: None,
                last_connection_error: None,
                last_logged_status: None,
                copy_screenshot: copy_screenshots_to_clipboard,
                screenshot_clipboard: None,
                screenshot_queued: false,
                screenshot: None,
                recording: None,
                recording_result: None,
                screenshot_result: None,
                show_update_rate,
                texture_uploads: 0,
                presented_frames: 0,
                texture_uploads_per_second: 0.0,
                receive_sample: None,
                receive_kbps: 0.0,
                traffic_sample: None,
                download_bytes_per_second: 0.0,
                upload_bytes_per_second: 0.0,
                live_fps: 0.0,
                password_entry: Zeroizing::new(String::new()),
                session_password: None,
            }))
        }),
    )
}

fn session_persistence_path(
    config_path: &Path,
    host_id: &str,
    protocol: DesktopProtocol,
) -> PathBuf {
    let mut hash = Sha256::new();
    hash.update(host_id.as_bytes());
    hash.update([0]);
    hash.update(protocol.label().as_bytes());
    let digest = hash.finalize();
    let filename = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    config_path.with_file_name(format!("remote-session-{filename}.ron"))
}

fn start_connection(
    host: crate::config::SshRemoteHost,
    config_path: &Path,
    protocol: DesktopProtocol,
    fit_window_size: Option<[u32; 2]>,
    session_password: Option<Zeroizing<String>>,
    ctx: &egui::Context,
) -> Arc<Mutex<Connection>> {
    match protocol {
        DesktopProtocol::Rdp => {
            let monitor_pixels = ctx.input(|input| {
                let viewport = input.viewport();
                let scale = viewport.native_pixels_per_point.unwrap_or(1.0);
                viewport.monitor_size.map(|size| size * scale)
            });
            let monitor_size = monitor_pixels.map(|size| {
                super::rdp::display_dimensions(size.x.round() as u32, size.y.round() as u32)
            });
            super::rdp::start(
                host,
                config_path.to_owned(),
                monitor_size,
                fit_window_size,
                session_password,
                ctx.clone(),
            )
        }
        DesktopProtocol::Vnc => {
            Connection::start(host, config_path.to_owned(), session_password, ctx.clone())
        }
    }
}

struct Viewer {
    focus: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    message: &'static str,
    framebuffer: Framebuffer,
    connection: Option<Arc<Mutex<Connection>>>,
    clipboard_sync: Option<super::clipboard_sync::ClipboardSync>,
    session_host: Option<crate::config::SshRemoteHost>,
    rdp_clipboard_display: Option<u16>,
    rdp_clipboard_display_entry: String,
    transfer: Option<crate::app::DesktopTransfer>,
    transfer_result: Option<Result<String, String>>,
    transfer_hidden: bool,
    transfer_upload: bool,
    config_path: PathBuf,
    screenshot_folder: Option<PathBuf>,
    recording_folder: Option<PathBuf>,
    ffmpeg_path: Option<PathBuf>,
    recording_fps: u32,
    recording_format: crate::config::RemoteRecordingFormat,
    texture: Option<egui::TextureHandle>,
    connection_backdrop: Option<egui::TextureHandle>,
    vnc_cursor_texture: Option<egui::TextureHandle>,
    vnc_cursor_revision: u64,
    show_vnc_cursor: bool,
    scaling: Scaling,
    rdp_painting: RdpPainting,
    rdp_frame_painting: RdpFramePainting,
    fullscreen: bool,
    toolbar_pinned: bool,
    toolbar_until: Option<Instant>,
    toolbar_rect: egui::Rect,
    dynamic_resize: bool,
    last_window_size: Option<[u32; 2]>,
    resize_deadline: Option<Instant>,
    view_only: bool,
    close_on_failure: bool,
    send_clipboard: bool,
    receive_clipboard: bool,
    capture: Capture,
    #[cfg(target_os = "linux")]
    native_keyboard: Option<super::x11_keyboard::NativeKeyboardCapture>,
    #[cfg(target_os = "linux")]
    native_keyboard_attempted: bool,
    #[cfg(target_os = "windows")]
    native_keyboard: Option<super::windows_keyboard::NativeKeyboardCapture>,
    #[cfg(target_os = "windows")]
    native_keyboard_attempted: bool,
    #[cfg(windows)]
    windows_system_keys: bool,
    #[cfg(windows)]
    windows_capture_release_key: u8,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    native_shortcut_tx: mpsc::Sender<super::input::HostShortcut>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    native_shortcut_rx: mpsc::Receiver<super::input::HostShortcut>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    host_key_enabled: bool,
    show_send_keys: bool,
    keyboard_capture_feedback: Option<String>,
    left_handed_mouse: bool,
    disable_smooth_scrolling: bool,
    host_name: String,
    protocol: DesktopProtocol,
    confirm_unencrypted_vnc: bool,
    clipboard_notice: Option<(Instant, String)>,
    send_clipboard_images: bool,
    clipboard_image_limit_bytes: usize,
    vnc_photo_revision: Option<u64>,
    vnc_clipboard: Option<(Instant, super::vnc_clipboard::VncClipboard)>,
    clipboard_upload_offer: Vec<std::path::PathBuf>,
    clipboard_prompt_dismissed: bool,
    clipboard_remote_prompt_revision: u64,
    remote_upload_picker: Option<crate::app::DesktopDirectoryPicker>,
    pending_upload_paths: Option<Vec<std::path::PathBuf>>,
    connection_error_notice: Option<(Instant, String)>,
    last_connection_error: Option<String>,
    last_logged_status: Option<String>,
    copy_screenshot: bool,
    screenshot_clipboard: Option<super::screenshot::ClipboardOwner>,
    screenshot_queued: bool,
    recording: Option<super::recording::Recording>,
    recording_result: Option<Result<PathBuf, String>>,
    screenshot: Option<mpsc::Receiver<super::screenshot::SaveResult>>,
    screenshot_result: Option<Result<PathBuf, String>>,
    test_pattern: bool,
    show_update_rate: bool,
    texture_uploads: u64,
    presented_frames: u64,
    texture_uploads_per_second: f64,
    receive_sample: Option<(Instant, u64)>,
    receive_kbps: f64,
    traffic_sample: Option<(Instant, u64, u64, u64, u64)>,
    download_bytes_per_second: f64,
    upload_bytes_per_second: f64,
    live_fps: f64,
    password_entry: Zeroizing<String>,
    session_password: Option<Zeroizing<String>>,
}

impl Viewer {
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

    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let frame = if let Some(connection) = &self.connection {
            let connection = connection.lock().unwrap();
            if connection.receiving_frame {
                self.screenshot_queued = true;
                return;
            }
            connection.framebuffer.snapshot()
        } else {
            self.framebuffer.snapshot()
        };
        self.screenshot_queued = false;
        let Some(frame) = frame else { return };
        let (sender, receiver) = mpsc::channel();
        self.screenshot = Some(receiver);
        self.screenshot_result = None;
        let host = self.host_name.clone();
        let protocol = self.protocol.label();
        let ctx = ctx.clone();
        let copy = self.copy_screenshot;
        let folder = self.screenshot_folder.clone();
        std::thread::spawn(move || {
            let _ = sender.send(super::screenshot::save_with_clipboard(
                frame, &host, protocol, copy, folder,
            ));
            ctx.request_repaint();
        });
    }

    fn screenshot_notification(&mut self, ctx: &egui::Context) {
        if let Some(receiver) = &self.screenshot {
            let result = match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Screenshot worker stopped unexpectedly.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.screenshot = None;
                self.screenshot_result = Some(result.map(|(path, clipboard)| {
                    if let Some(result) = clipboard {
                        match result {
                            Ok(clipboard) => {
                                self.screenshot_clipboard = Some(clipboard);
                                self.clipboard_notice =
                                    Some((Instant::now(), "Screenshot copied".into()));
                            }
                            Err(error) => {
                                self.clipboard_notice = Some((
                                    Instant::now(),
                                    format!("Could not copy screenshot: {error}"),
                                ));
                            }
                        }
                    }
                    path
                }));
            }
        }
        let Some(result) = &self.screenshot_result else {
            return;
        };
        let mut close = false;
        let mut failure = None;
        egui::Area::new(egui::Id::new("remote_screenshot_result"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-14.0, -14.0))
            .movable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.ctx().screen_rect().width().min(330.0) - 32.0);
                    match result {
                        Ok(path) => {
                            ui.strong("Screenshot saved");
                            ui.label(path.display().to_string());
                            ui.horizontal_wrapped(|ui| {
                                if ui.button("Open file").clicked() {
                                    failure = super::screenshot::open(path)
                                        .err()
                                        .map(|error| error.to_string());
                                }
                                if ui.button("Show in folder").clicked() {
                                    if let Some(folder) = path.parent() {
                                        failure = super::screenshot::open(folder)
                                            .err()
                                            .map(|error| error.to_string());
                                    }
                                }
                            });
                        }
                        Err(error) => {
                            ui.label(error);
                        }
                    }
                    close = ui.button("Dismiss").clicked();
                });
            });
        if close {
            self.screenshot_result = None;
        } else if let Some(error) = failure {
            self.screenshot_result = Some(Err(format!("Could not open the screenshot: {error}")));
        }
    }

    fn send_keys(&mut self, keys: &[u32]) {
        let Some(connection) = &self.connection else {
            return;
        };
        let keyboard_capture = self.capture.keyboard_capture();
        #[cfg(target_os = "linux")]
        self.native_keyboard.take();
        #[cfg(target_os = "windows")]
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
        #[cfg(target_os = "linux")]
        {
            self.native_keyboard_attempted = false;
            self.keyboard_capture_feedback = None;
        }
        #[cfg(target_os = "windows")]
        {
            self.native_keyboard_attempted = false;
            self.keyboard_capture_feedback = None;
        }
    }

    fn toggle_recording(&mut self, ctx: &egui::Context) {
        if let Some(recording) = &self.recording {
            recording.stop();
            return;
        }
        if let Some(connection) = &self.connection {
            if connection.lock().unwrap().connected && self.texture.is_some() {
                self.recording_result = None;
                self.recording = Some(super::recording::Recording::start(
                    connection.clone(),
                    ctx.clone(),
                    self.recording_folder.clone(),
                    self.ffmpeg_path.clone(),
                    self.recording_fps,
                    self.recording_format,
                ));
            }
        }
    }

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

    fn reconnect(&mut self, ctx: &egui::Context) {
        let Some(host) = self.session_host.clone() else { return };
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.native_keyboard.take();
            self.native_keyboard_attempted = false;
        }
        if let Some(connection) = &self.connection {
            connection.lock().unwrap().stop();
        }
        self.resize_deadline = None;
        if let Some(frame) = self.connection.as_ref()
            .and_then(|connection| connection.lock().unwrap().framebuffer.snapshot())
        {
            self.connection_backdrop = Some(ctx.load_texture(
                "remote-connection-backdrop", blurred_backdrop(&frame), egui::TextureOptions::LINEAR,
            ));
        }
        self.texture = None;
        self.framebuffer = Framebuffer::default();
        self.connection = Some(start_connection(
            host,
            &self.config_path,
            self.protocol,
            self.last_window_size,
            self.session_password.clone(),
            ctx,
        ));
        ctx.request_repaint();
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
                for (label, keys) in [
                    ("Ctrl+Alt+Del", &[0xffe3, 0xffe9, 0xffff][..]),
                    ("Alt+Tab", &[0xffe9, 0xff09][..]),
                    ("Alt+F4", &[0xffe9, 0xffc1][..]),
                    ("Super / Windows key", &[0xffeb][..]),
                    ("Super+Tab", &[0xffeb, 0xff09][..]),
                    ("Win+L", &[0xffeb, b'l' as u32][..]),
                    ("Win+D", &[0xffeb, b'd' as u32][..]),
                    ("Ctrl+Shift+Esc", &[0xffe3, 0xffe1, 0xff1b][..]),
                    ("Print Screen", &[0xff61][..]),
                    ("Escape", &[0xff1b][..]),
                    ("Ctrl+C", &[0xffe3, b'c' as u32][..]),
                    ("Ctrl+V", &[0xffe3, b'v' as u32][..]),
                    ("Ctrl+Shift+C", &[0xffe3, 0xffe1, b'c' as u32][..]),
                    ("Ctrl+Shift+V", &[0xffe3, 0xffe1, b'v' as u32][..]),
                ] {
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
                                | Input::ClipboardImage(_)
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
                        self.capture.set_native_modifiers(true, |event| input.send(event));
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
                let hook_owns_modifiers = self.native_keyboard.is_some();
                self.capture.set_native_modifiers(hook_owns_modifiers, |event| connection.lock().unwrap().send_input(event));
            }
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
                                | Input::ClipboardImage(_)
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

impl Drop for Viewer {
    fn drop(&mut self) {
        #[cfg(any(windows, target_os = "linux"))]
        self.native_keyboard.take();
        if let Some(connection) = &self.connection {
            connection.lock().unwrap().stop();
        }
    }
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
        if self.dynamic_resize && self.last_window_size.is_none() {
            ctx.request_repaint();
        } else if self.connection.is_none() && !self.confirm_unencrypted_vnc {
            if let Some(host) = &self.session_host {
                self.connection = Some(start_connection(
                    host.clone(),
                    &self.config_path,
                    self.protocol,
                    if self.dynamic_resize {
                        self.last_window_size
                    } else {
                        None
                    },
                    None,
                    ctx,
                ));
            }
        }
        let prompt = self.connection.as_ref().and_then(|connection| {
            let state = connection.lock().unwrap();
            state.trust_prompt.as_ref().map(|prompt| {
                (
                    prompt.subject.clone(),
                    prompt.fingerprint.clone(),
                    prompt.answer.clone(),
                )
            })
        });
        if let Some((subject, fingerprint, answer)) = prompt {
            use super::trust::Choice;
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("Verify the RDP certificate");
                ui.label(
                    "Compare the fingerprint with the server administrator before trusting it.",
                );
                ui.label(format!("Subject: {subject}"));
                ui.label("SHA-256");
                ui.monospace(fingerprint);
                ui.horizontal_wrapped(|ui| {
                    for (label, choice) in [
                        ("Cancel", Choice::Cancel),
                        ("Trust once", Choice::Once),
                        ("Always trust", Choice::Always),
                    ] {
                        if ui.button(label).clicked() {
                            let _ = answer.send(choice);
                        }
                    }
                });
            });
            return;
        }
        if self.confirm_unencrypted_vnc {
            let mut choice = None;
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.with_layout(
                    egui::Layout::centered_and_justified(egui::Direction::TopDown),
                    |ui| {
                        egui::Frame::none()
                            .fill(ui.visuals().widgets.noninteractive.bg_fill)
                            .rounding(egui::Rounding::same(12.0))
                            .inner_margin(egui::Margin::same(24.0))
                            .show(ui, |ui| {
                                ui.set_max_width(520.0);
                                ui.heading("Direct VNC is not encrypted");
                                ui.add_space(8.0);
                                ui.label(format!(
                                    "The connection to {} will send screen data and input without transport encryption. Use an SSH tunnel when possible.",
                                    self.host_name
                                ));
                                ui.add_space(16.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button("Use SSH tunnel").clicked() {
                                        choice = Some(0);
                                    }
                                    if ui.button("Continue directly").clicked() {
                                        choice = Some(1);
                                    }
                                    if ui.button("Cancel").clicked() {
                                        choice = Some(2);
                                    }
                                });
                            });
                    },
                );
            });
            match choice {
                Some(0) => {
                    if let Some(host) = &mut self.session_host {
                        if let Some(profile) = &mut host.vnc {
                            profile.tunnel_via_ssh = true;
                        }
                    }
                    self.confirm_unencrypted_vnc = false;
                    ctx.request_repaint();
                }
                Some(1) => {
                    self.confirm_unencrypted_vnc = false;
                    ctx.request_repaint();
                }
                Some(2) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                _ => {}
            }
            return;
        }
        let (
            updates,
            status,
            connected,
            reconnect_at,
            finished,
            password_retry,
            connected_since,
            received_bytes,
            sent_bytes,
            remote_cursor,
            (remote_clipboard_revision, remote_clipboard_file_count),
            clipboard_file_download_progress,
            clipboard_file_download,
            rdp_playback_status,
        ) = if let Some(connection) = &self.connection {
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
            (
                if connection.receiving_frame {
                    Vec::new()
                } else if self.protocol == DesktopProtocol::Rdp
                    && self.rdp_frame_painting == RdpFramePainting::FullFrame
                {
                    paint_full_frame(&mut connection.framebuffer)
                } else {
                    connection.framebuffer.take_updates()
                },
                connection.status.clone(),
                connection.connected,
                connection.reconnect_at,
                connection.finished,
                connection.password_retry,
                connection.connected_since,
                connection.received_bytes.load(Ordering::Relaxed),
                connection.sent_bytes.load(Ordering::Relaxed),
                connection.vnc_cursor.as_ref().map(|image| {
                    (
                        image.clone(),
                        connection.vnc_cursor_hotspot,
                        connection.vnc_cursor_position,
                        connection.vnc_cursor_revision,
                    )
                }),
                connection.remote_clipboard_offer,
                connection.clipboard_file_download_progress.clone(),
                connection.clipboard_file_download.take(),
                rdp_playback_status,
            )
        } else {
            (
                self.framebuffer.take_updates(),
                self.message.into(),
                false,
                None,
                false,
                false,
                None,
                0,
                0,
                None,
                (0, 0),
                None,
                None,
                super::rdp::PlaybackStatus::default(),
            )
        };
        if self.connection.is_some() && self.last_logged_status.as_deref() != Some(&status) {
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
            && self.last_connection_error.as_deref() != Some(&status)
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
        if let Some(result) = clipboard_file_download {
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
            if let Some((image, _, _, revision)) = &remote_cursor {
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
        if !connected || self.view_only {
            self.clipboard_upload_offer.clear();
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
            clipboard.set_focused(connected && viewer_has_focus(ctx));
            if let Some(notice) = clipboard.take_notice() {
                self.clipboard_notice = Some((Instant::now(), notice.into()));
            }
            if connected && self.send_clipboard && !self.view_only {
                if let Some(connection) = &self.connection {
                    if let Some(pending) = clipboard.take_pending() {
                        let event = match pending {
                            super::clipboard_sync::PendingClipboard::Text(text) => Some(Input::ClipboardText(text)),
                            super::clipboard_sync::PendingClipboard::Image(image) if self.send_clipboard_images => {
                                if let Some((_, remote)) = &self.vnc_clipboard {
                                    remote.send(image);
                                    None
                                } else if self.protocol == DesktopProtocol::Rdp {
                                    Some(Input::ClipboardImage(image))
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
        if !updates.is_empty() {
            self.presented_frames = self.presented_frames.wrapping_add(1);
        }
        if connected && self.show_update_rate {
            let (since, previous_rx, previous_tx, frames, uploads) =
                self.traffic_sample.get_or_insert_with(|| {
                    (
                        Instant::now(),
                        received_bytes,
                        sent_bytes,
                        self.presented_frames,
                        self.texture_uploads,
                    )
                });
            let elapsed = since.elapsed();
            let interval = Duration::from_secs(1);
            if elapsed >= interval {
                self.live_fps = updates_per_second(*frames, self.presented_frames, elapsed);
                self.download_bytes_per_second =
                    received_bytes.saturating_sub(*previous_rx) as f64 / elapsed.as_secs_f64();
                self.upload_bytes_per_second =
                    sent_bytes.saturating_sub(*previous_tx) as f64 / elapsed.as_secs_f64();
                self.texture_uploads_per_second =
                    updates_per_second(*uploads, self.texture_uploads, elapsed);
                self.traffic_sample = Some((
                    Instant::now(),
                    received_bytes,
                    sent_bytes,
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
        self.texture_uploads = self.texture_uploads.wrapping_add(updates.len() as u64);
        for update in updates {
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
        let fullscreen = ctx
            .input(|input| input.viewport().fullscreen)
            .unwrap_or(self.fullscreen);
        self.fullscreen = fullscreen;
        let pinned = self.toolbar_pinned || !connected;
        let now = Instant::now();
        let screen = ctx.screen_rect();
        let visible = self.toolbar_until.is_some_and(|until| until > now);
        let hovered = ctx.pointer_hover_pos().is_some_and(|pos| {
            pos.y <= screen.top() + 5.0 || (visible && self.toolbar_rect.contains(pos))
        });
        if hovered || (visible && ctx.memory(|memory| memory.any_popup_open())) {
            self.toolbar_until = Some(now + Duration::from_secs(2));
        }
        let overlay_until = self.toolbar_until.filter(|until| *until > now);
        if let Some(recorder) = &self.recording {
            let result = match recorder.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Recording worker stopped.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.recording = None;
                self.recording_result = Some(result);
            }
        }
        let mut reload = false;
        let mut begin_clipboard_download = false;
        let mut begin_clipboard_upload = false;
        let toolbar = |ui: &mut egui::Ui| {
            let width = ui.available_width();
            let rates = (self.show_update_rate && connected).then(|| format!(
                "{} {:.1} FPS   {} {}/s   {} {}/s",
                crate::lucide::GAUGE, self.live_fps,
                crate::lucide::DOWNLOAD, crate::sensors::format_bytes(self.download_bytes_per_second as u64),
                crate::lucide::UPLOAD, crate::sensors::format_bytes(self.upload_bytes_per_second as u64),
            ));
            let rate_font = egui::FontId::proportional(11.0);
            let rates_inline = rates.is_some() && width >= 970.0;
            let rate_width = rates.as_ref().filter(|_| rates_inline).map_or(0.0, |rate| {
                ui.painter().layout_no_wrap(rate.clone(), rate_font.clone(), egui::Color32::WHITE).size().x + 16.0
            });
            let controls_width = (width - rate_width).max(0.0);
            let compact = controls_width < 930.0;
            let mut visuals = egui::Visuals::dark();
            for widget in [
                &mut visuals.widgets.noninteractive,
                &mut visuals.widgets.inactive,
                &mut visuals.widgets.hovered,
                &mut visuals.widgets.active,
                &mut visuals.widgets.open,
            ] {
                widget.bg_stroke = egui::Stroke::NONE;
                widget.rounding = egui::Rounding::same(7.0);
            }
            visuals.window_stroke = egui::Stroke::NONE;
            visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
            visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_gray(43);
            visuals.widgets.active.weak_bg_fill = TOOLBAR_BLUE;
            visuals.selection.bg_fill = TOOLBAR_BLUE;
            *ui.visuals_mut() = visuals;
            let gap = 4.0;
            ui.spacing_mut().item_spacing.x = gap;
            ui.spacing_mut().interact_size.y = 30.0;
            ui.set_min_height(30.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(controls_width, 34.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt("remote_desktop_toolbar_controls")
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                let status_text = if self.test_pattern {
                    "Test pattern"
                } else if connected {
                    "Connected"
                } else {
                    "Disconnected"
                };
                let status_icon = if self.test_pattern {
                    crate::lucide::IMAGE
                } else if connected {
                    "●"
                } else {
                    crate::lucide::ALERT_TRIANGLE
                };
                let status_color = if self.test_pattern {
                    ui.visuals().text_color()
                } else if connected {
                    egui::Color32::from_rgb(52, 211, 153)
                } else {
                    ui.visuals().warn_fg_color
                };
                let badge = egui::Frame::none()
                    .fill(if connected && !self.test_pattern { egui::Color32::from_rgb(18, 36, 30) } else { egui::Color32::from_gray(31) })
                    .rounding(egui::Rounding::same(7.0))
                    .inner_margin(egui::Margin::symmetric(9.0, 4.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(format!("{status_icon} {status_text}"))
                                .size(11.5)
                                .strong().color(status_color),
                        );
                    });
                toolbar_tip(badge.response, &status);
                toolbar_divider(ui);
                let scaling_menu = ui.scope(|ui| {
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::from_gray(29);
                    egui::ComboBox::from_id_salt("remote_scaling")
                    .selected_text(format!("{} {}", crate::lucide::MAXIMIZE, scale_label(self.scaling)))
                    .width(if compact { 60.0 } else { 74.0 })
                    .show_ui(ui, |ui| {
                        for scale in [Scaling::Fit, Scaling::Native, Scaling::Fill] {
                            ui.selectable_value(&mut self.scaling, scale, scale_label(scale));
                        }
                    })
                }).inner;
                toolbar_tip(scaling_menu.response, "Change how the remote display fits this window");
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
                if finished {
                    if let Some(host) = &self.session_host {
                        if ui.button("Edit settings").clicked() {
                            let mut output = std::io::stdout().lock();
                            if writeln!(output, "{}", super::session::EDIT_SETTINGS)
                                .and_then(|()| output.flush())
                                .is_err()
                            {
                                self.clipboard_notice =
                                    Some((Instant::now(), "Could not open settings".into()));
                            }
                        }
                        if ui.button("Retry").clicked() {
                            self.connection = Some(start_connection(
                                host.clone(),
                                &self.config_path,
                                self.protocol,
                                if self.dynamic_resize {
                                    self.last_window_size
                                } else {
                                    None
                                },
                                None,
                                ctx,
                            ));
                            self.texture = None;
                            ctx.request_repaint();
                        }
                    }
                }
                if toolbar_toggle_button(
                    ui,
                    crate::lucide::ACTIVITY,
                    "Show remote update rates",
                    self.show_update_rate,
                    true,
                )
                .clicked()
                {
                    self.show_update_rate = !self.show_update_rate;
                    ctx.request_repaint();
                }
                ui.add_enabled_ui(connected, |ui| {
                    let stats = ui.scope(|ui| {
                        ui.spacing_mut().interact_size = egui::vec2(30.0, 28.0);
                        ui.spacing_mut().button_padding = egui::vec2(6.0, 5.0);
                        ui.menu_button(toolbar_icon_text(crate::lucide::INFO), |ui| {
                        ui.set_min_width(360.0);
                        ui.label(self.protocol.label());
                        ui.label(&status);
                        let ssh_audio = self.connection.as_ref().and_then(|connection| {
                            let connection = connection.lock().unwrap();
                            connection.audio_status.as_ref().map(|status| *status.lock().unwrap())
                        });
                        if let Some(status) = ssh_audio {
                            ui.label(format!("Audio  {status}"));
                        } else if self.protocol == DesktopProtocol::Rdp {
                            ui.label(format!("Audio  {}", rdp_playback_status.label()));
                        }
                        if let Some(texture) = &self.texture {
                            let [width, height] = texture.size();
                            ui.label(format!("Remote resolution  {width} × {height}"));
                        }
                        if let Some(since) = connected_since {
                            let seconds = since.elapsed().as_secs();
                            ui.label(format!(
                                "Session time  {}:{:02}",
                                seconds / 60,
                                seconds % 60
                            ));
                            let elapsed = since.elapsed().as_secs_f64();
                            if elapsed >= 1.0 {
                                let kbps = received_bytes as f64 * 8.0 / elapsed / 1000.0;
                                ui.label(format!("Average protocol receive rate  {kbps:.1} kbps"));
                            }
                            let now = Instant::now();
                            if self.receive_sample.map_or(true, |(sampled_at, _)| {
                                sampled_at.elapsed() >= Duration::from_secs(1)
                            }) {
                                if let Some((sampled_at, previous_bytes)) = self.receive_sample {
                                    self.receive_kbps = receive_kilobits_per_second(
                                        previous_bytes,
                                        received_bytes,
                                        sampled_at.elapsed(),
                                    );
                                }
                                self.receive_sample = Some((now, received_bytes));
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
                let incoming_audio = self.connection.as_ref().and_then(|connection| {
                    let connection = connection.lock().unwrap();
                    (connection.audio_status.is_some() || rdp_playback_status.enabled())
                        .then(|| connection.incoming_audio_muted.clone())
                });
                let audio_enabled = incoming_audio.as_ref().is_some_and(|muted| !muted.load(Ordering::Relaxed));
                let (audio_icon, audio_tip) = match (connected && incoming_audio.is_some(), audio_enabled) {
                    (false, _) => (crate::lucide::VOLUME_X, "Incoming audio is unavailable. Enable playback in the connection settings and reconnect."),
                    (true, true) => (crate::lucide::VOLUME_2, "Mute incoming audio"),
                    (true, false) => (crate::lucide::VOLUME_X, "Unmute incoming audio"),
                };
                if toolbar_toggle_button(ui, audio_icon, audio_tip, connected && audio_enabled,
                    connected && incoming_audio.is_some()).clicked()
                {
                    if let Some(muted) = incoming_audio {
                        muted.store(audio_enabled, Ordering::Relaxed);
                    }
                }
                if self.protocol == DesktopProtocol::Rdp {
                    if self.connection.is_some() {
                        let mut resize_to_fit = self.dynamic_resize;
                        let mut requested_size = None;
                        ui
                            .add_enabled_ui(
                                connected && !self.view_only,
                                |ui| {
                                    ui.menu_button(
                                        toolbar_icon_text(crate::lucide::MONITOR),
                                        |ui| {
                                            ui.checkbox(&mut resize_to_fit, "Resize to fit window");
                                            toolbar_divider(ui);
                                            for size in [
                                                [426, 240],
                                                [640, 360],
                                                [854, 480],
                                                [960, 540],
                                                [1280, 720],
                                                [1024, 768],
                                                [1366, 768],
                                                [1600, 900],
                                                [1920, 1080],
                                            ] {
                                                if ui
                                                    .button(format!("{} × {}", size[0], size[1]))
                                                    .clicked()
                                                {
                                                    requested_size = Some(size);
                                                    ui.close_menu();
                                                }
                                            }
                                        },
                                    )
                                    .response
                                }
                            )
                            .inner
                            .hover_tip("Change remote display resolution");
                        if resize_to_fit != self.dynamic_resize {
                            self.dynamic_resize = resize_to_fit;
                            self.last_window_size = None;
                        }
                        if let Some(size) = requested_size {
                            self.dynamic_resize = false;
                            reload = true;
                            self.last_window_size = Some(size);
                        }
                    }
                }
                if self.protocol == DesktopProtocol::Vnc {
                    if let Some(connection) = &self.connection {
                        let connection = connection.lock().unwrap();
                        let menu = ui
                            .add_enabled_ui(
                                connected && !self.view_only && connection.vnc_screen.is_some(),
                                |ui| {
                                    ui.scope(|ui| {
                                        ui.spacing_mut().interact_size = egui::vec2(30.0, 28.0);
                                        ui.spacing_mut().button_padding = egui::vec2(6.0, 5.0);
                                        ui.menu_button(toolbar_icon_text(crate::lucide::MONITOR), |ui| {
                                        for size in [
                                            [426, 240],
                                            [640, 360],
                                            [854, 480],
                                            [960, 540],
                                            [1280, 720],
                                            [1024, 768],
                                            [1366, 768],
                                            [1600, 900],
                                            [1920, 1080],
                                            [2560, 1440],
                                        ] {
                                            if ui
                                                .button(format!("{} × {}", size[0], size[1]))
                                                .clicked()
                                            {
                                                if let Some(screen) = connection.vnc_screen {
                                                    connection.send_input(Input::VncResize {
                                                        size,
                                                        screen,
                                                    });
                                                }
                                                ui.close_menu();
                                            }
                                        }
                                    })
                                    .response
                                    }).inner
                                },
                            )
                            .inner
                            .hover_tip("Change remote display resolution");
                        if connection.vnc_screen.is_none() {
                            menu.disabled_hover_tip(
                                "The VNC server must support single-screen remote resizing.",
                            );
                        }
                    }
                }
                if toolbar_icon_button(
                    ui,
                    if fullscreen { crate::lucide::MINIMIZE } else { crate::lucide::MAXIMIZE },
                    if fullscreen { "Exit fullscreen" } else { "Enter fullscreen" },
                    true,
                )
                .clicked()
                {
                    self.fullscreen = !fullscreen;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
                }
                toolbar_divider(ui);
                let transfer_in_toolbar = self.transfer.is_some()
                    || clipboard_file_download_progress.is_some()
                    || (self.transfer_hidden && self.transfer_result.is_some());
                for (upload, icon, default_tip, can_start, start) in [
                    (
                        false,
                        crate::lucide::DOWNLOAD,
                        "Download copied remote files",
                        self.receive_clipboard && remote_clipboard_file_count > 0,
                        &mut begin_clipboard_download,
                    ),
                    (
                        true,
                        crate::lucide::UPLOAD,
                        "Upload files to an SSH destination folder",
                        self.send_clipboard,
                        &mut begin_clipboard_upload,
                    ),
                ] {
                    let show_progress = transfer_in_toolbar && self.transfer_upload == upload;
                    if toolbar_tip(ui.add_enabled(
                        show_progress || (!transfer_in_toolbar && connected && !self.view_only && can_start),
                        egui::Button::new(toolbar_icon_text(icon))
                            .fill(if show_progress { TRANSFER_ACCENT_BG } else { egui::Color32::from_gray(23) })
                            .min_size(egui::vec2(32.0, 30.0))
                            .rounding(8.0),
                    ), if show_progress { "Show file transfer" } else { default_tip }).clicked() {
                        if show_progress {
                            self.transfer_hidden = false;
                        } else {
                            *start = true;
                        }
                    }
                }
                toolbar_divider(ui);
                {
                    let rdp = self.protocol == DesktopProtocol::Rdp;
                    let send = self.send_clipboard && !self.view_only;
                    let enabled = connected && (send || self.receive_clipboard) && (rdp || x11_display.is_some());
                    let response = toolbar_toggle_button(
                        ui,
                        crate::lucide::CLIPBOARD,
                        match (rdp, self.send_clipboard_images) {
                            (true, true) => "Stop syncing copied images. Right-click to share files.",
                            (true, false) => "Sync copied images. Right-click to share files.",
                            (false, _) if x11_display.is_none() => "Set a custom X11 clipboard display in the VNC profile for this port.",
                            (false, true) => "Stop syncing clipboard images over SSH.",
                            (false, false) => "Sync clipboard images over SSH. Requires xclip on the VNC host.",
                        },
                        self.send_clipboard_images,
                        enabled,
                    );
                    let (sending_image, ssh_image_bytes) = self.vnc_clipboard.as_ref()
                        .map_or((false, 0), |(_, bridge)| bridge.image_progress());
                    let image_notice = self.clipboard_notice.as_ref().and_then(|(time, text)| {
                        if time.elapsed() >= Duration::from_secs(3) { return None; }
                        match text.as_str() {
                            "Remote clipboard image copied to this device." => Some("Image copied to this PC"),
                            "Image available on the remote clipboard." => Some("Image copied to remote"),
                            _ => None,
                        }
                    });
                    if connected && (sending_image || image_notice.is_some() || ssh_image_bytes > 0 || self.connection.as_ref().is_some_and(|connection| {
                        connection.lock().unwrap().receiving_clipboard_image
                    })) {
                        egui::Area::new(egui::Id::new("clipboard_image_progress"))
                            .order(egui::Order::Foreground)
                            .interactable(false)
                            .fixed_pos(response.rect.left_bottom() + egui::vec2(0.0, 5.0))
                            .show(ctx, |ui| {
                                egui::Frame::popup(ui.style())
                                    .rounding(10.0)
                                    .inner_margin(egui::Margin::same(8.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            transfer_icon(ui, crate::lucide::CLIPBOARD, true, 22.0);
                                            if sending_image {
                                                ui.spinner();
                                                ui.label("Sending clipboard image");
                                            } else if let Some(notice) = image_notice.filter(|_| ssh_image_bytes == 0) {
                                                ui.label(notice);
                                            } else {
                                                ui.spinner();
                                                ui.label("Receiving clipboard image");
                                            }
                                            if ssh_image_bytes > 0 {
                                                ui.label(crate::sensors::format_bytes(ssh_image_bytes));
                                            }
                                        });
                                    });
                            });
                    }
                    if response.clicked() {
                        self.send_clipboard_images = !self.send_clipboard_images;
                        ctx.data_mut(|data| data.insert_persisted(egui::Id::new("clipboard_images"), self.send_clipboard_images));
                        if let Some(clipboard) = &self.clipboard_sync {
                            clipboard.set_send_images(self.send_clipboard_images && send);
                        }
                        self.sync_incoming_images();
                        ctx.request_repaint();
                    }
                    if enabled && send {
                        let mut choose_files = false;
                        response.context_menu(|ui| {
                            if rdp && self.session_host.as_ref().is_some_and(|host| {
                                host.rdp.as_ref().is_some_and(|profile| {
                                    profile.gateway.trim().is_empty() && (profile.same_username_as_ssh
                                        || profile.username.trim() == host.user.trim())
                                })
                            }) {
                                ui.label("X11 clipboard display");
                                ui.label("Run echo $DISPLAY inside this RDP desktop.");
                                ui.text_edit_singleline(&mut self.rdp_clipboard_display_entry);
                                let display = parse_clipboard_display(&self.rdp_clipboard_display_entry);
                                if ui.add_enabled(display.is_some(), egui::Button::new("Use X11 for this session")).clicked() {
                                    self.rdp_clipboard_display = display;
                                    self.vnc_clipboard = None;
                                    self.send_clipboard_images = true;
                                    if let Some(clipboard) = &self.clipboard_sync {
                                        clipboard.set_send_images(true);
                                        clipboard.resend_local_image();
                                    }
                                    ui.close_menu();
                                    ctx.request_repaint();
                                }
                                ui.separator();
                            }
                            if self.send_clipboard_images && ui.button("Resend copied image").clicked() {
                                if let Some(clipboard) = &self.clipboard_sync {
                                    clipboard.resend_local_image();
                                }
                                ui.close_menu();
                            }
                            if rdp && ui.button("Share files with the remote PC…").clicked() {
                                choose_files = true;
                                ui.close_menu();
                            }
                        });
                        if choose_files {
                            if let Some(paths) = rfd::FileDialog::new()
                                .set_title("Share files with the remote PC")
                                .pick_files()
                            {
                                if let Some(connection) = &self.connection {
                                    let connection = connection.lock().unwrap();
                                    if connection.connected && connection.connected_since == connected_since {
                                        connection.send_input(Input::ClipboardFiles(paths));
                                        self.clipboard_notice = Some((Instant::now(), "Files offered to the remote clipboard".into()));
                                    }
                                }
                            }
                        }
                    }
                }
                let screenshot_tooltip = if self.screenshot_queued {
                    "Waiting for a remote frame"
                } else if self.screenshot.is_some() {
                    "Saving screenshot"
                } else {
                    "Save screenshot"
                };
                if toolbar_icon_button(
                    ui,
                    crate::lucide::IMAGE,
                    screenshot_tooltip,
                    self.texture.is_some() && self.screenshot.is_none() && !self.screenshot_queued,
                )
                .clicked()
                {
                    self.take_screenshot(ctx);
                }
                if let Some(recorder) = &self.recording {
                    let paused = recorder.paused();
                    let color = if paused {
                        egui::Color32::from_rgb(245, 189, 82)
                    } else {
                        egui::Color32::from_rgb(255, 64, 73)
                    };
                    let seconds = recorder.duration().as_secs();
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgb(14, 20, 30))
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(44, 57, 74)))
                        .rounding(egui::Rounding::same(18.0))
                        .inner_margin(egui::Margin::symmetric(7.0, 3.0))
                        .show(ui, |ui| {
                            ui.spacing_mut().interact_size.y = 23.0;
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (dot, _) = ui.allocate_exact_size(egui::vec2(13.0, 23.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 6.0, color.gamma_multiply(0.25));
                            ui.painter().circle_filled(dot.center(), 3.8, color);
                            ui.separator();
                            ui.label(egui::RichText::new(format!("{:02}:{:02}", seconds / 60, seconds % 60))
                                .size(13.0).monospace().strong().color(egui::Color32::WHITE))
                                .hover_tip(format!("{} · {}", if paused { "Paused" } else { "Recording" },
                                    crate::sensors::format_bytes(recorder.output_bytes())));
                            let (icon, tip) = if paused {
                                (crate::lucide::PLAY, "Resume recording")
                            } else {
                                (crate::lucide::PAUSE, "Pause recording")
                            };
                            let pause = egui::Button::new(toolbar_icon_text(icon))
                                .fill(egui::Color32::from_rgb(31, 42, 58))
                                .rounding(egui::Rounding::same(7.0)).min_size(egui::vec2(24.0, 23.0));
                            if toolbar_tip(ui.add(pause), tip).clicked() {
                                recorder.toggle_pause();
                                ctx.request_repaint();
                            }
                            let stop = egui::Button::new(toolbar_icon_text(crate::lucide::STOP)
                                .color(egui::Color32::from_rgb(255, 90, 99)))
                                .fill(egui::Color32::from_rgb(72, 26, 34))
                                .rounding(egui::Rounding::same(7.0)).min_size(egui::vec2(24.0, 23.0));
                            if toolbar_tip(ui.add(stop), "Stop and save recording").clicked() {
                                recorder.stop();
                            }
                        });
                    if !paused {
                        ctx.request_repaint_after(Duration::from_secs(1));
                    }
                } else if toolbar_icon_button(
                    ui,
                    crate::lucide::CIRCLE_DOT,
                    "Start recording",
                    connected && self.texture.is_some(),
                ).clicked() {
                    self.toggle_recording(ctx);
                }
                if toolbar_toggle_button(
                    ui,
                    crate::lucide::COPY,
                    "Copy viewer screenshots to this PC’s clipboard",
                    self.copy_screenshot,
                    true,
                )
                .clicked()
                {
                    self.copy_screenshot = !self.copy_screenshot;
                }
                ui.add_enabled_ui(connected && !self.view_only, |ui| {
                    ui.spacing_mut().interact_size = egui::vec2(30.0, 28.0);
                    ui.spacing_mut().button_padding = egui::vec2(6.0, 5.0);
                    let send_keys = ui.menu_button(toolbar_icon_text(crate::lucide::KEY), |ui| {
                        let shortcuts: &[(&str, &[u32])] = &[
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
                        for &(label, keys) in shortcuts {
                            if ui.button(label).clicked() {
                                self.send_keys(keys);
                                ui.close_menu();
                            }
                        }
                        ui.menu_button("Function keys", |ui| {
                            for number in 1..=12 {
                                if ui.button(format!("F{number}")).clicked() {
                                    self.send_keys(&[0xffbd + number]);
                                    ui.close_menu();
                                }
                            }
                        });
                    });
                    send_keys
                        .response
                        .hover_tip("Send a keyboard shortcut to the remote PC");
                });
                let view_only_response = toolbar_toggle_button(
                    ui,
                    if self.view_only { crate::lucide::EYE } else { crate::lucide::EYE_OFF },
                    if self.view_only { "Disable view-only mode" } else { "Enable view-only mode" },
                    self.view_only,
                    connected,
                );
                if view_only_response.clicked() {
                    self.view_only = !self.view_only;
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
                    if let Some(connection) = &self.connection {
                        let connection = connection.lock().unwrap();
                        if self.view_only {
                            self.capture
                                .release(|event| connection.send_input(event));
                        } else {
                            self.capture.set_keyboard_capture(true, |_| {});
                        }
                    }
                }
                toolbar_divider(ui);
                if connected {
                    let label = if self.toolbar_pinned { "Unpin" } else { "Pin" };
                    if ui
                        .add(
                            egui::Button::new(label)
                                .fill(if self.toolbar_pinned { TOOLBAR_BLUE } else { egui::Color32::from_gray(28) })
                                .min_size(egui::vec2(58.0, 30.0))
                                .rounding(egui::Rounding::same(8.0)),
                        )
                        .hover_tip(if self.toolbar_pinned {
                            "Unpin toolbar"
                        } else {
                            "Keep toolbar visible"
                        })
                        .clicked()
                    {
                        self.toolbar_pinned = !self.toolbar_pinned;
                        self.toolbar_until = Some(now + Duration::from_secs(2));
                        ctx.request_repaint();
                    }
                }
                if toolbar_toggle_button(ui, crate::lucide::REFRESH_CW, "Reload remote desktop",
                    false, connected || finished).clicked()
                {
                    reload = true;
                }
                if toolbar_tip(ui.add(
                    egui::Button::new(toolbar_icon_text(crate::lucide::LOG_OUT)
                        .color(egui::Color32::from_rgb(248, 103, 102)))
                        .fill(egui::Color32::from_gray(37))
                        .rounding(egui::Rounding::same(7.0))
                        .min_size(egui::vec2(30.0, 28.0)),
                ), "Disconnect remote desktop")
                .clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                                });
                            });
                    },
                );
                if rates_inline {
                    toolbar_divider(ui);
                    if let Some(rate) = &rates {
                        ui.label(egui::RichText::new(rate).font(rate_font.clone()).color(egui::Color32::GRAY));
                    }
                }
            });
            if let Some(rate) = rates.filter(|_| !rates_inline) {
                ui.label(egui::RichText::new(rate).font(rate_font).color(egui::Color32::GRAY));
            }
        };
        if pinned {
            egui::TopBottomPanel::top("viewer_tools")
                .frame(
                    egui::Frame::none()
                        .fill(ctx.style().visuals.panel_fill)
                        .inner_margin(egui::Margin::symmetric(4.0, 3.0)),
                )
                .show(ctx, |ui| { toolbar_frame().show(ui, toolbar); });
        } else if let Some(until) = overlay_until {
            ctx.request_repaint_after(until - now);
            self.toolbar_rect = egui::Area::new(egui::Id::new("floating_viewer_tools"))
                .fixed_pos(screen.left_top())
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.set_max_width(screen.width());
                    toolbar_frame().show(ui, toolbar);
                })
                .response
                .rect;
        }
        if let Some((shown, label)) = self.connection_error_notice.clone() {
            let remaining = Duration::from_secs(8).saturating_sub(shown.elapsed());
            if !remaining.is_zero() {
                let mut dismiss = false;
                egui::Area::new(egui::Id::new("remote_connection_error"))
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 42.0))
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style())
                            .fill(egui::Color32::from_rgb(75, 25, 28))
                            .show(ui, |ui| {
                                ui.set_max_width(380.0);
                                ui.horizontal(|ui| {
                                    ui.label(toolbar_icon_text(crate::lucide::ALERT_TRIANGLE));
                                    ui.label(label);
                                    dismiss = ui
                                        .small_button(toolbar_icon_text(crate::lucide::X))
                                        .clicked();
                                });
                            });
                    });
                if dismiss {
                    self.connection_error_notice = None;
                } else {
                    ctx.request_repaint_after(remaining);
                }
            } else {
                self.connection_error_notice = None;
            }
        }
        if let Some((shown, label)) = self.clipboard_notice.clone() {
            let remaining = Duration::from_secs(2).saturating_sub(shown.elapsed());
            if !remaining.is_zero() {
                egui::Area::new(egui::Id::new("clipboard_activity"))
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 92.0))
                    .order(egui::Order::Foreground)
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(label));
                    });
                ctx.request_repaint_after(remaining);
            } else {
                self.clipboard_notice = None;
            }
        }
        let mut dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        if let Some(result) = self.transfer.as_mut().and_then(crate::app::DesktopTransfer::poll) {
            self.transfer = None;
            self.transfer_result = Some(result);
        }
        let show_remote_offer = connected
            && !self.view_only
            && self.receive_clipboard
            && remote_clipboard_file_count > 0;
        let show_local_offer = connected
            && !self.view_only
            && self.send_clipboard
            && ctx.input(|input| input.focused)
            && !self.clipboard_upload_offer.is_empty();
        let transfer_active = self.transfer.is_some() || clipboard_file_download_progress.is_some();
        let mut start_download = begin_clipboard_download;
        let mut start_upload = begin_clipboard_upload;
        let mut dismiss_prompt = false;
        let show_clipboard_prompt = !self.clipboard_prompt_dismissed
            && ((show_remote_offer && self.connection.as_ref().is_some_and(|connection| {
                connection.lock().unwrap().remote_offer_has_non_image
            })) || (show_local_offer && self.clipboard_upload_offer.iter()
                .any(|path| !super::clipboard_image::is_image_file(path))));
        let mut transfer_overlay = None;
        if !self.transfer_hidden && (transfer_active || self.transfer_result.is_some() || show_clipboard_prompt) {
            let preferred_width = if transfer_active { 400.0 } else { 300.0 };
            let width = (screen.width() - 48.0).clamp(180.0, preferred_width);
            let window = egui::Area::new(egui::Id::new("clipboard_file_transfer"))
                .default_pos(egui::pos2(screen.right() - width - 40.0, screen.top() + 56.0))
                .order(egui::Order::Foreground)
                .movable(true)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style())
                        .fill(egui::Color32::from_rgb(22, 25, 34))
                        .stroke(egui::Stroke::NONE)
                        .rounding(16.0)
                        .inner_margin(egui::Margin::same(16.0))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.spacing_mut().item_spacing.y = 10.0;
                                let upload = self.transfer_upload;
                                let direction_icon = if upload { crate::lucide::UPLOAD } else { crate::lucide::DOWNLOAD };
                                let is_offer = !transfer_active && self.transfer_result.is_none();
                                let title = |ui: &mut egui::Ui| {
                                    let icon = if is_offer { crate::lucide::CLIPBOARD } else { direction_icon };
                                    transfer_icon(ui, icon, true, 25.0).on_hover_text("Drag to move");
                                    let title = if is_offer { "Clipboard file transfer" } else { "File transfer" };
                                    ui.label(egui::RichText::new(title).size(14.0).strong());
                                };
                                let mut actions = |ui: &mut egui::Ui| {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let cancel_label = if upload { "Cancel upload" } else { "Cancel download" };
                                        let cancel = egui::Button::new(egui::RichText::new(cancel_label)
                                            .color(egui::Color32::from_rgb(245, 138, 149)))
                                            .fill(egui::Color32::from_rgb(42, 29, 39))
                                            .rounding(8.0)
                                            .min_size(egui::vec2(0.0, 26.0));
                                        if ui.add(cancel).clicked() {
                                            if let Some(transfer) = &self.transfer {
                                                transfer.cancel();
                                            } else if let Some(connection) = &self.connection {
                                                connection.lock().unwrap().send_input(Input::CancelClipboardDownload);
                                            }
                                        }
                                        let hide = egui::Button::new(format!("{} Hide", crate::lucide::EYE_OFF))
                                            .fill(TRANSFER_ROW_BG)
                                            .rounding(8.0)
                                            .min_size(egui::vec2(0.0, 26.0));
                                        if ui.add(hide).on_hover_text("Show progress again from the toolbar").clicked() {
                                            self.transfer_hidden = true;
                                        }
                                    });
                                };
                                ui.horizontal(|ui| {
                                    title(ui);
                                    if transfer_active && width >= 300.0 {
                                        actions(ui);
                                    }
                                });
                                if transfer_active && width < 300.0 {
                                    actions(ui);
                                }
                                if transfer_active {
                                    let details = if let Some(transfer) = &self.transfer {
                                        transfer.progress.as_ref().map(|progress| (
                                            progress.name.as_str(), progress.completed, progress.count,
                                            progress.bytes, progress.total_bytes, progress.speed,
                                            progress.next.as_deref(),
                                        ))
                                    } else {
                                        clipboard_file_download_progress.as_ref().map(|progress| (
                                            progress.name.as_str(), progress.completed, progress.total,
                                            progress.bytes, progress.size, None, None,
                                        ))
                                    };
                                    let status = if upload { "Uploading" } else { "Downloading" };
                                    let (name, completed, count, bytes, total, speed, next) =
                                        details.unwrap_or((if upload { "Preparing upload…" } else { "Preparing download…" }, 0, 0, 0, None, None, None));
                                    let fraction = total.filter(|total| *total > 0)
                                        .map(|total| (bytes as f32 / total as f32).clamp(0.0, 1.0));
                                    ui.horizontal(|ui| {
                                        transfer_icon(ui, crate::lucide::FILE_TEXT, false, 36.0);
                                        let name_width = (ui.available_width() - 56.0).max(0.0);
                                        ui.vertical(|ui| {
                                            ui.set_width(name_width);
                                            let name = name.escape_debug().to_string();
                                            ui.add(egui::Label::new(egui::RichText::new(&name).size(15.0).strong()).truncate())
                                                .on_hover_text(name);
                                            if count > 0 {
                                                ui.label(egui::RichText::new(format!("Item {} of {count}", completed + 1)).color(TRANSFER_MUTED));
                                            }
                                        });
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if let Some(fraction) = fraction {
                                                ui.label(egui::RichText::new(format!("{:.0}%", fraction * 100.0)).size(23.0).strong());
                                            } else {
                                                ui.spinner();
                                            }
                                        });
                                    });
                                    ui.add(egui::ProgressBar::new(fraction.unwrap_or(0.0))
                                        .desired_width(width)
                                        .desired_height(6.0)
                                        .fill(TRANSFER_BLUE));
                                    ui.horizontal(|ui| {
                                        if details.is_some() {
                                            let bytes = crate::sensors::format_bytes(bytes);
                                            let amount = total.map_or(bytes.clone(), |total| format!("{bytes} / {}", crate::sensors::format_bytes(total)));
                                            ui.label(amount);
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(egui::RichText::new(status).color(TRANSFER_MUTED));
                                            ui.label(egui::RichText::new("•").color(TRANSFER_BLUE));
                                        });
                                    });
                                    if let Some(speed) = speed {
                                        ui.weak(format!("{} /s", crate::sensors::format_bytes(speed)));
                                    }
                                    if let Some(next) = next {
                                        ui.add(egui::Label::new(format!("Next: {}", next.escape_debug())).truncate())
                                            .on_hover_text(next);
                                    }
                                } else if let Some(result) = self.transfer_result.clone() {
                                    let (message, failed) = match result {
                                        Ok(message) => (message, false),
                                        Err(message) => (message, true),
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(if failed {
                                            egui::RichText::new(&message).color(ui.visuals().error_fg_color)
                                        } else {
                                            egui::RichText::new(&message)
                                        });
                                        if ui.button("Dismiss").clicked() {
                                            self.transfer_result = None;
                                            self.clipboard_prompt_dismissed = true;
                                        }
                                    });
                                } else {
                                    if show_remote_offer && !self.clipboard_prompt_dismissed {
                                        let label = if remote_clipboard_file_count == 1 {
                                            "Download 1 copied file".to_owned()
                                        } else {
                                            format!("Download {remote_clipboard_file_count} copied files")
                                        };
                                        start_download |= transfer_offer_row(ui, crate::lucide::DOWNLOAD, &label).clicked();
                                    }
                                    if show_local_offer && !self.clipboard_prompt_dismissed {
                                        let count = self.clipboard_upload_offer.len();
                                        let label = if count == 1 {
                                            "Upload 1 copied file".to_owned()
                                        } else {
                                            format!("Upload {count} copied files")
                                        };
                                        start_upload |= ui.add_enabled_ui(dropped.is_empty(), |ui| {
                                            transfer_offer_row(ui, crate::lucide::UPLOAD, &label)
                                        }).inner.clicked();
                                    }
                                    if show_clipboard_prompt {
                                        dismiss_prompt = ui.add(egui::Button::new(egui::RichText::new("Cancel").color(TRANSFER_MUTED))
                                            .fill(egui::Color32::from_rgb(18, 21, 29))
                                            .rounding(9.0)
                                            .min_size(egui::vec2(width, 30.0))).clicked();
                                    }
                                }
                            });
                        });
                });
            transfer_overlay = Some(window.response.rect);
        }
        if start_download {
            if let Some(directory) = rfd::FileDialog::new()
                .set_title("Choose a folder for remote clipboard files")
                .pick_folder()
            {
                if let Some(connection) = &self.connection {
                    let connection = connection.lock().unwrap();
                    if connection.connected && connection.connected_since == connected_since {
                        self.transfer_upload = false;
                        self.transfer_hidden = false;
                        if self.protocol == DesktopProtocol::Rdp {
                            connection.send_input(Input::DownloadClipboardFiles {
                                directory,
                                revision: remote_clipboard_revision,
                            });
                            self.transfer_result = None;
                        } else if connection.remote_clipboard_offer.0 == remote_clipboard_revision {
                            if let Some(host) = &self.session_host {
                                self.transfer = Some(crate::app::DesktopTransfer::clipboard_download(
                                    host,
                                    connection.remote_clipboard_paths.clone(),
                                    directory,
                                    ctx.clone(),
                                ));
                                self.transfer_result = None;
                            }
                        }
                    }
                }
            }
        }
        if start_upload {
            let paths = self.clipboard_upload_offer.clone();
            if paths.is_empty() {
                self.transfer_result = Some(Err(
                    "No local files were detected on the clipboard. Copy files in your local file manager and try Upload again.".into(),
                ));
            } else {
                self.pending_upload_paths = Some(paths);
                self.remote_upload_picker = Some(crate::app::DesktopDirectoryPicker::default());
                self.transfer_result = None;
                self.clipboard_prompt_dismissed = true;
            }
        }
        let picker_result = self.remote_upload_picker.as_mut().and_then(|picker| {
            self.session_host.as_ref().and_then(|host| {
                picker.show(
                    ctx,
                    host,
                    egui::Id::new(("desktop_upload_folder", &self.host_name)),
                )
            })
        });
        if let Some(destination) = picker_result {
            self.remote_upload_picker = None;
            if let Some(directory) = destination {
                if let (Some(host), Some(paths)) =
                    (&self.session_host, self.pending_upload_paths.take())
                {
                    self.transfer_upload = true;
                    self.transfer_hidden = false;
                    self.transfer = Some(crate::app::DesktopTransfer::upload_to(
                        host,
                        paths,
                        directory,
                        ctx.clone(),
                    ));
                }
            } else {
                self.pending_upload_paths = None;
            }
        }
        if dismiss_prompt {
            self.clipboard_prompt_dismissed = true;
        }
        if connected && !self.view_only && !dropped.is_empty() {
            if self.transfer.is_none() && clipboard_file_download_progress.is_none() {
                if dropped.iter().any(|path| !path.exists()) {
                    dropped = rfd::FileDialog::new()
                        .set_title("Choose local files to upload to the SSH PC")
                        .pick_files()
                        .unwrap_or_default();
                }
            }
            if self.transfer.is_none()
                && clipboard_file_download_progress.is_none()
                && !dropped.is_empty()
            {
                self.pending_upload_paths = Some(dropped);
                self.remote_upload_picker = Some(crate::app::DesktopDirectoryPicker::default());
                self.transfer_result = None;
            }
        }
        if let Some(result) = &self.recording_result {
            let mut open = true;
            let title = match result {
                Ok(path) => recording_result_label(self.recording_format, path.is_dir()),
                Err(_) => "Recording failed",
            };
            egui::Area::new(egui::Id::new("remote_recording_result"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 48.0))
                .movable(false)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).rounding(12.0)
                        .inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                        ui.set_width((ctx.screen_rect().width() - 48.0).clamp(160.0, 360.0));
                        ui.horizontal(|ui| {
                            ui.strong(title);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                open = !ui.button(crate::lucide::X).on_hover_text("Dismiss").clicked();
                            });
                        });
                        ui.add_space(6.0);
                        match result {
                            Ok(path) => ui.add(egui::Label::new(path.to_string_lossy()).wrap().selectable(true)),
                            Err(error) => ui.label(error),
                        };
                    });
                });
            if !open {
                self.recording_result = None;
            }
        }
        if reload {
            self.reconnect(ctx);
            return;
        }
        let resizing = self.resize_deadline.is_some();
        if resizing || (!connected && !finished && !password_retry && self.connection.is_some()) {
            if self.connection_backdrop.is_none() && self.texture.is_some() {
                if let Some(frame) = self.connection.as_ref()
                    .and_then(|connection| connection.lock().unwrap().framebuffer.snapshot())
                {
                    self.connection_backdrop = Some(ctx.load_texture(
                        "remote-connection-backdrop", blurred_backdrop(&frame), egui::TextureOptions::LINEAR,
                    ));
                }
            }
            let mut cancel = false;
            egui::Area::new(egui::Id::new("remote_connection_overlay"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .movable(false)
                .show(ctx, |ui| {
                    let screen = ctx.screen_rect();
                    let background = ui.painter().with_clip_rect(screen);
                    if let Some(texture) = &self.connection_backdrop {
                        background.image(
                            texture.id(), screen,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    background.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(175));
                    egui::Frame::popup(ui.style())
                        .stroke(egui::Stroke::NONE)
                        .inner_margin(egui::Margin::same(20.0))
                        .rounding(16.0)
                        .show(ui, |ui| {
                        ui.set_width((ctx.screen_rect().width() - 64.0).clamp(200.0, 320.0));
                        ui.vertical_centered(|ui| {
                            ui.add_space(14.0);
                            ui.add(egui::Spinner::new().size(40.0).color(TOOLBAR_BLUE));
                            ui.add_space(12.0);
                            if resizing {
                                ui.heading("Reconnecting");
                                ui.label("Applying the new display resolution.");
                                ctx.request_repaint_after(Duration::from_millis(100));
                            } else if let Some(deadline) = reconnect_at {
                                let remaining = deadline.saturating_duration_since(Instant::now());
                                ui.heading(format!("Reconnecting in {}s", remaining.as_secs_f64().ceil() as u64));
                                ui.label("Connection lost. Trying again automatically.");
                                ctx.request_repaint_after(Duration::from_millis(100));
                            } else {
                                ui.heading(if self.connection_backdrop.is_some() { "Reconnecting" } else { "Connecting" });
                                ui.label(&status);
                            }
                            ui.add_space(12.0);
                            cancel = ui.button(if reconnect_at.is_some() { "Cancel retry" } else { "Cancel" }).clicked();
                            ui.add_space(10.0);
                        });
                    });
                });
            if cancel {
                let mut close = true;
                if let Some(connection) = &self.connection {
                    let mut connection = connection.lock().unwrap();
                    if connection.reconnect_at.take().is_some() {
                        connection.finished = true;
                        close = false;
                        ctx.request_repaint();
                    }
                }
                if close {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        } else {
            self.connection_backdrop = None;
        }
        self.screenshot_notification(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.dynamic_resize {
                let size = ctx.screen_rect().size() * ctx.pixels_per_point();
                let dimensions = super::rdp::display_dimensions(size.x as u32, size.y as u32);
                if (connected || self.connection.is_none())
                    && self.last_window_size != Some(dimensions)
                {
                    self.last_window_size = Some(dimensions);
                    if connected {
                        self.resize_deadline = Some(Instant::now() + Duration::from_millis(300));
                    } else if self.connection.is_none() {
                        ctx.request_repaint();
                    }
                }
            }
            if let Some(deadline) = self.resize_deadline {
                if Instant::now() >= deadline {
                    self.resize_deadline = None;
                    self.reconnect(ctx);
                    return;
                }
                ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
            }
            if resizing {
                ui.painter().rect_filled(ui.max_rect(), 0.0, egui::Color32::BLACK);
                return;
            }
            let Some(texture) = &self.texture else {
                self.send_loading_keyboard(ctx);
                if password_retry && self.session_host.is_some() {
                    let mut retry = false;
                    ui.with_layout(
                        egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            egui::Frame::popup(ui.style()).show(ui, |ui| {
                                ui.set_max_width(420.0);
                                ui.heading("Sign-in needs a password");
                                ui.label(&status);
                                ui.add_space(8.0);
                                ui.label(
                                    "Enter a password for this session. It will not be saved.",
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut *self.password_entry)
                                        .password(true)
                                        .hint_text("Password"),
                                );
                                if self.protocol == DesktopProtocol::Vnc {
                                    ui.label("Classic VNC accepts at most 8 password bytes.");
                                }
                                let valid = !self.password_entry.is_empty()
                                    && (self.protocol != DesktopProtocol::Vnc
                                        || self.password_entry.len() <= 8);
                                retry = ui
                                    .add_enabled(
                                        valid,
                                        egui::Button::new("Connect for this session"),
                                    )
                                    .clicked();
                            });
                        },
                    );
                    if retry {
                        if let Some(host) = &self.session_host {
                            self.session_password = Some(std::mem::take(&mut self.password_entry));
                            self.connection = Some(start_connection(
                                host.clone(),
                                &self.config_path,
                                self.protocol,
                                if self.dynamic_resize {
                                    self.last_window_size
                                } else {
                                    None
                                },
                                self.session_password.clone(),
                                ctx,
                            ));
                            self.texture = None;
                            ctx.request_repaint();
                        }
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(if finished {
                            "Connection ended"
                        } else {
                            &status
                        });
                    });
                }
                return;
            };
            let native = texture.size_vec2() / ctx.pixels_per_point();
            let pixels = texture.size();
            let mut clip = ui.clip_rect();
            let screen = if self.scaling == Scaling::Native {
                egui::ScrollArea::both()
                    .show(ui, |ui| {
                        clip = ui.clip_rect();
                        ui.image((texture.id(), native)).rect
                    })
                    .inner
            } else {
                let canvas = ui.available_rect_before_wrap();
                let size = if self.scaling == Scaling::Fit {
                    native * (canvas.width() / native.x).min(canvas.height() / native.y)
                } else {
                    canvas.size()
                };
                let screen = egui::Rect::from_center_size(canvas.center(), size);
                ui.painter().image(
                    texture.id(),
                    screen,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                screen
            };
            if self.protocol == DesktopProtocol::Vnc && self.show_vnc_cursor {
                if let (Some(texture), Some((_, hotspot, Some(position), _))) =
                    (&self.vnc_cursor_texture, &remote_cursor)
                {
                    let scale = egui::vec2(
                        screen.width() / pixels[0] as f32,
                        screen.height() / pixels[1] as f32,
                    );
                    let cursor_origin = screen.min
                        + egui::vec2(
                            (position[0] as f32 - hotspot[0] as f32) * scale.x,
                            (position[1] as f32 - hotspot[1] as f32) * scale.y,
                        );
                    ui.painter().with_clip_rect(clip).image(
                        texture.id(),
                        egui::Rect::from_min_size(cursor_origin, texture.size_vec2() * scale),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
            }
            self.send_input(ctx, screen, clip, pixels, transfer_overlay);
        });
        #[cfg(target_os = "linux")]
        self.handle_native_shortcuts(ctx);
        self.send_keys_window(ctx);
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

const TRANSFER_BLUE: egui::Color32 = egui::Color32::from_rgb(53, 132, 228);
const TRANSFER_MUTED: egui::Color32 = egui::Color32::from_rgb(154, 160, 176);
const TRANSFER_ACCENT_BG: egui::Color32 = egui::Color32::from_rgb(29, 47, 72);
const TRANSFER_ROW_BG: egui::Color32 = egui::Color32::from_rgb(37, 40, 51);

fn transfer_icon(ui: &mut egui::Ui, icon: &str, accent: bool, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
    paint_transfer_icon(ui, rect, icon, accent);
    response
}

fn paint_transfer_icon(ui: &egui::Ui, rect: egui::Rect, icon: &str, accent: bool) {
    let (fill, color) = if accent {
        (TRANSFER_ACCENT_BG, TRANSFER_BLUE)
    } else {
        (TRANSFER_ROW_BG, ui.visuals().text_color())
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon,
        egui::FontId::proportional(rect.height() * 0.58), color);
}

fn transfer_offer_row(ui: &mut egui::Ui, icon: &str, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label));
    let fill = if response.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { TRANSFER_ROW_BG };
    ui.painter().rect_filled(rect, 10.0, fill);
    paint_transfer_icon(ui, egui::Rect::from_center_size(egui::pos2(rect.left() + 22.0, rect.center().y), egui::Vec2::splat(28.0)), icon, true);
    let text_rect = egui::Rect::from_min_max(rect.min + egui::vec2(44.0, 0.0), rect.max - egui::vec2(25.0, 0.0));
    ui.painter().with_clip_rect(text_rect).text(text_rect.left_center(), egui::Align2::LEFT_CENTER, label,
        egui::FontId::proportional(13.0), ui.visuals().text_color());
    ui.painter().text(egui::pos2(rect.right() - 14.0, rect.center().y),
        egui::Align2::CENTER_CENTER, crate::lucide::CHEVRON_RIGHT, egui::FontId::proportional(14.0), TRANSFER_MUTED);
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 10.0, egui::Stroke::new(2.0_f32, TRANSFER_BLUE));
    }
    response
}

fn key_sequence(keys: &[u32]) -> impl Iterator<Item = (u32, bool)> + '_ {
    keys.iter()
        .map(|&key| (key, true))
        .chain(keys.iter().rev().map(|&key| (key, false)))
}

fn should_close_after_failure(close_on_failure: bool, finished: bool, connected: bool) -> bool {
    close_on_failure && finished && !connected
}

fn recording_result_label(
    format: crate::config::RemoteRecordingFormat,
    is_directory: bool,
) -> &'static str {
    match (format, is_directory) {
        (crate::config::RemoteRecordingFormat::PngSequence, _) => "PNG sequence saved to",
        (_, true) => "FFmpeg unavailable. PNG frames saved to",
        (_, false) => "Recording saved to",
    }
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

#[cfg(test)]
#[test]
fn close_on_failure_waits_until_retries_finish() {
    assert!(!should_close_after_failure(true, false, false));
    assert!(!should_close_after_failure(true, true, true));
    assert!(should_close_after_failure(true, true, false));
    assert!(!should_close_after_failure(false, true, false));
}

#[cfg(test)]
#[test]
fn recording_result_distinguishes_selected_png_from_fallback() {
    use crate::config::RemoteRecordingFormat::{Mp4, PngSequence};

    assert_eq!(
        recording_result_label(PngSequence, true),
        "PNG sequence saved to"
    );
    assert_eq!(
        recording_result_label(Mp4, true),
        "FFmpeg unavailable. PNG frames saved to"
    );
    assert_eq!(recording_result_label(Mp4, false), "Recording saved to");
}

fn scale_label(scale: Scaling) -> &'static str {
    match scale {
        Scaling::Fit => "Fit",
        Scaling::Native => "100%",
        Scaling::Fill => "Fill",
    }
}

fn updates_per_second(previous: u64, current: u64, elapsed: Duration) -> f64 {
    if elapsed.is_zero() {
        0.0
    } else {
        current.saturating_sub(previous) as f64 / elapsed.as_secs_f64()
    }
}

#[cfg(test)]
mod persistence_tests {
    use super::session_persistence_path;
    use crate::remote_desktop::credentials::DesktopProtocol;
    use std::path::Path;

    #[test]
    fn window_state_is_stable_and_isolated_by_host_and_protocol() {
        let config = Path::new("/tmp/servers.json");
        let rdp = session_persistence_path(config, "host-a", DesktopProtocol::Rdp);
        assert_eq!(
            rdp,
            session_persistence_path(config, "host-a", DesktopProtocol::Rdp)
        );
        assert_ne!(
            rdp,
            session_persistence_path(config, "host-b", DesktopProtocol::Rdp)
        );
        assert_ne!(
            rdp,
            session_persistence_path(config, "host-a", DesktopProtocol::Vnc)
        );
        assert_eq!(rdp.parent(), config.parent());
    }
}

fn receive_kilobits_per_second(previous: u64, current: u64, elapsed: Duration) -> f64 {
    if elapsed.is_zero() {
        0.0
    } else {
        current.saturating_sub(previous) as f64 * 8.0 / elapsed.as_secs_f64() / 1000.0
    }
}

fn blurred_backdrop(frame: &egui::ColorImage) -> egui::ColorImage {
    let [source_w, source_h] = frame.size;
    let width = source_w.min(160);
    let height = (source_h * width / source_w).clamp(1, 160);
    let thumbnail = image::RgbaImage::from_fn(width as u32, height as u32, |x, y| {
        let index = y as usize * source_h / height * source_w + x as usize * source_w / width;
        image::Rgba(frame.pixels[index].to_array())
    });
    let blurred = image::imageops::blur(&thumbnail, 3.5);
    egui::ColorImage::from_rgba_unmultiplied([width, height], blurred.as_raw())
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

fn write_test_pattern(framebuffer: &mut Framebuffer) -> Result<(), &'static str> {
    let size = [960, 540];
    framebuffer.resize(size)?;
    let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let checker = if (x / 60 + y / 60) % 2 == 0 { 120 } else { 75 };
            rgba.extend_from_slice(&[
                (x * 255 / size[0]) as u8,
                (y * 255 / size[1]) as u8,
                checker,
                255,
            ]);
        }
    }
    framebuffer.write_rgba(
        Region {
            origin: [0, 0],
            size,
        },
        &rgba,
    )
}
