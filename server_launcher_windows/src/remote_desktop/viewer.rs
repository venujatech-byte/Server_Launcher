include!("../../../shared/remote_desktop/viewer.rs");

pub(crate) fn run(
    host_id: &str,
    protocol: DesktopProtocol,
    path: &Path,
    theme: &str,
    test_pattern: bool,
) -> eframe::Result<()> {
    let config = ConfigFile::load_from_file(path);
    let show_update_rate = config.remote_desktop.show_live_fps;
    #[cfg(target_os = "linux")]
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
    let (send_clipboard, receive_clipboard, default_images) = clipboard_policy(
        viewer_host.as_ref(), protocol, config.remote_desktop.clipboard_images,
    );
    let clipboard_enabled = send_clipboard || receive_clipboard;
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
                data.get_persisted::<bool>(egui::Id::new("clipboard_images")).unwrap_or(default_images)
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
                #[cfg(target_os = "linux")]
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
    #[cfg(target_os = "linux")]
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

    fn clipboard_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        connected: bool,
        connected_since: Option<Instant>,
        x11_display: Option<u16>,
    ) {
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
}
