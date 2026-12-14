pub(crate) fn run(
    host_id: &str,
    protocol: DesktopProtocol,
    path: &Path,
    theme: &str,
    test_pattern: bool,
    inherited: bool,
) -> eframe::Result<()> {
    let (selected, settings) = if inherited {
        let (host, settings) = super::session::bootstrap::read(&mut std::io::stdin().lock(), host_id, protocol)
            .map_err(|error| eframe::Error::AppCreation(Box::new(error)))?;
        (Some(host), settings)
    } else {
        // The explicit legacy CLI route still supports standalone and test-pattern launches.
        let config = ConfigFile::load_from_file(path);
        (config.ssh_hosts.into_iter().find(|host| host.id == host_id), config.remote_desktop)
    };
    let show_update_rate = settings.show_live_fps;
    #[cfg(target_os = "linux")]
    let host_key_enabled = settings.host_key_enabled;
    let screenshot_folder = settings.screenshot_folder.clone();
    let recording_folder = settings.recording_folder.clone();
    let ffmpeg_path = settings.ffmpeg_path.clone();
    let recording_fps = settings.recording_fps;
    let recording_format = settings.recording_format;
    let copy_screenshots_to_clipboard = settings.copy_screenshots_to_clipboard;
    let clipboard_image_limit_bytes =
        usize::from(settings.clipboard_image_limit_mb.clamp(1, 64)) * 1024 * 1024;
    let warn_unencrypted_vnc = settings.warn_unencrypted_vnc;
    let default_scaling = settings.default_scaling;
    let rdp_options = super::rdp::RuntimeOptions {
        clipboard_image_limit_bytes,
        h264_library_path: settings.h264_library_path.clone(),
    };
    let profile = selected.as_ref();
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
        viewer_host.as_ref(), protocol, settings.clipboard_images,
    );
    let clipboard_enabled = send_clipboard || receive_clipboard;
    let config_path = path.to_owned();
    let palette = ThemeMode::from_id_str(theme).palette();
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let (native_shortcut_tx, native_shortcut_rx) = mpsc::channel();
    let (viewport, native) = native_viewport(&title, &palette);
    let options = eframe::NativeOptions {
        viewport: viewport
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
                    sync.set_send_images(outbound_images_enabled(share_images, send_clipboard, view_only));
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
                rdp_options,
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
                windows_system_keys: settings.send_windows_system_keys,
                #[cfg(windows)]
                windows_capture_release_key: settings.windows_capture_release_function_key.clamp(10, 12),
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
                clipboard_image_written: None,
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
                native,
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
    rdp_options: super::rdp::RuntimeOptions,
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
    clipboard_image_written: Option<(Instant, Instant)>,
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
    native: NativeViewer,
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
