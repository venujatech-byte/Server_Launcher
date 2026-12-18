use super::{
    credentials::{self, DesktopProtocol},
    framebuffer::{Framebuffer, Region},
    profile::{Clipboard, Encoding, Quality},
    tunnel::{self, DesktopStream},
};
use crate::config::SshRemoteHost;
use des::{
    cipher::{Block, BlockEncrypt, KeyInit},
    Des,
};
use std::{
    hash::{BuildHasher, RandomState},
    io::{self, BufReader, Read, Write},
    net::{IpAddr, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub(crate) const CLIPBOARD_LIMIT: usize = 1024 * 1024;

const RAW: i32 = 0;
const COPY_RECT: i32 = 1;
const TIGHT: i32 = 7;
const ZRLE: i32 = 16;
const RICH_CURSOR: i32 = -239;
const X_CURSOR: i32 = -240;
const POINTER_POS: [i32; 2] = [-225, -232];
const DESKTOP_SIZE: i32 = -223;
const EXTENDED_DESKTOP_SIZE: i32 = -308;
const FENCE_ENCODING: i32 = -312;
const CONTINUOUS_UPDATES_ENCODING: i32 = -313;
const CONTINUOUS_UPDATES_MESSAGE: u8 = 150;
const FENCE_MESSAGE: u8 = 248;
const FENCE_REQUEST: u32 = 1 << 31;
const FENCE_BLOCK_FLAGS: u32 = 3;
const COMPRESS_LEVEL_0: i32 = -256;
const QUALITY_LEVEL_0: i32 = -32;
const MAX_ZRLE_COMPRESSED: usize = 64 * 1024 * 1024;
const MAX_TIGHT_COMPRESSED: usize = 64 * 1024 * 1024;

const TIMEOUT: Duration = Duration::from_secs(8);
const TUNNEL_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Key {
        keysym: u32,
        physical_key: Option<egui::Key>,
        pressed: bool,
    },
    #[cfg(target_os = "windows")]
    RdpKey {
        scan_code: u8,
        extended: bool,
        pressed: bool,
    },
    #[cfg(windows)]
    RdpKeyboardSync(u8),
    Pointer {
        x: u16,
        y: u16,
        buttons: u8,
    },
    PointerMove {
        x: u16,
        y: u16,
        buttons: u8,
    },
    PointerExtra {
        x: u16,
        y: u16,
        button: u8,
        pressed: bool,
    },
    UnicodeText(char),
    ClipboardText(String),
    ClipboardImage(super::clipboard_image::ClipboardImage, super::clipboard_image::ImageSendEpoch),
    ClipboardFiles(Vec<PathBuf>),
    DownloadClipboardFiles { directory: PathBuf, revision: u64 },
    CancelClipboardDownload,
    VncResize {
        size: [u16; 2],
        screen: [u8; 16],
    },
}

impl Input {
    fn write(self, stream: &mut impl Write) -> io::Result<bool> {
        match self {
            Self::ClipboardText(text) => {
                let Some(text): Option<Vec<u8>> = text
                    .chars()
                    .map(|ch| u8::try_from(u32::from(ch)).ok())
                    .collect()
                else {
                    return Ok(false);
                };
                let [a, b, c, d] = (text.len() as u32).to_be_bytes();
                stream.write_all(&[6, 0, 0, 0, a, b, c, d])?;
                stream.write_all(&text).map(|()| true)
            }
            Self::ClipboardImage(..) | Self::ClipboardFiles(_) | Self::DownloadClipboardFiles { .. } | Self::CancelClipboardDownload => {
                Ok(false)
            }
            #[cfg(target_os = "windows")]
            Self::RdpKey { .. } | Self::RdpKeyboardSync(_) => Ok(false),
            Self::UnicodeText(ch) => {
                let codepoint = u32::from(ch);
                let keysym = if codepoint <= 0xff {
                    codepoint
                } else {
                    0x0100_0000 | codepoint
                };
                let [a, b, c, d] = keysym.to_be_bytes();
                stream.write_all(&[4, 1, 0, 0, a, b, c, d])?;
                stream.write_all(&[4, 0, 0, 0, a, b, c, d]).map(|()| false)
            }
            Self::VncResize {
                size: [width, height],
                mut screen,
            } => {
                let [w0, w1] = width.to_be_bytes();
                let [h0, h1] = height.to_be_bytes();
                screen[4..12].copy_from_slice(&[0, 0, 0, 0, w0, w1, h0, h1]);
                let mut message = [0; 24];
                message[..8].copy_from_slice(&[251, 0, w0, w1, h0, h1, 1, 0]);
                message[8..].copy_from_slice(&screen);
                stream.write_all(&message).map(|()| false)
            }
            Self::Key {
                keysym, pressed, ..
            } => {
                let [a, b, c, d] = keysym.to_be_bytes();
                stream
                    .write_all(&[4, u8::from(pressed), 0, 0, a, b, c, d])
                    .map(|()| false)
            }
            Self::Pointer { x, y, buttons } | Self::PointerMove { x, y, buttons } => {
                let [a, b] = x.to_be_bytes();
                let [c, d] = y.to_be_bytes();
                stream.write_all(&[5, buttons, a, b, c, d]).map(|()| false)
            }
            // Classic RFB has no separate side-button event; its high button-mask bits
            // are commonly interpreted as wheel events by servers.
            Self::PointerExtra { .. } => Ok(false),
        }
    }
}

fn clipboard_unsupported_reason(event: &Input) -> Option<&'static str> {
    match event {
        Input::ClipboardText(text) if text.chars().any(|ch| u32::from(ch) > 0xff) => {
            Some("Classic VNC can send Latin-1 text only")
        }
        Input::ClipboardImage(..) => Some("Classic VNC does not support clipboard images"),
        Input::ClipboardFiles(_) => Some("Classic VNC does not support clipboard files"),
        Input::DownloadClipboardFiles { .. } => {
            Some("Classic VNC does not support clipboard file downloads")
        }
        _ => None,
    }
}

fn enqueue_input(sender: &mpsc::SyncSender<Input>, overflow: &AtomicBool, event: Input) {
    #[cfg(all(windows, debug_assertions))]
    let keyboard = matches!(&event, Input::Key { .. } | Input::RdpKey { .. } | Input::UnicodeText(_));
    let result = sender.try_send(event);
    #[cfg(all(windows, debug_assertions))]
    if keyboard {
        use super::key_trace::{count, Route};
        count(match &result {
            Ok(()) => Route::Queued,
            Err(mpsc::TrySendError::Full(_)) => Route::Full,
            Err(mpsc::TrySendError::Disconnected(_)) => Route::Closed,
        });
    }
    if let Err(mpsc::TrySendError::Full(event)) = result {
        if !matches!(event, Input::PointerMove { .. }) {
            // Disconnect rather than lose key releases when the network is stalled.
            overflow.store(true, Ordering::Release);
        }
    }
}

#[cfg(target_os = "windows")]
#[derive(Clone)]
pub(crate) struct InputHandle {
    sender: mpsc::SyncSender<Input>,
    overflow: Arc<AtomicBool>,
}

#[cfg(target_os = "windows")]
impl InputHandle {
    pub(crate) fn send(&self, event: Input) {
        #[cfg(debug_assertions)]
        super::key_trace::count(super::key_trace::Route::Hook);
        enqueue_input(&self.sender, &self.overflow, event);
    }
}

pub(crate) struct Connection {
    pub(crate) incoming_audio_muted: Arc<AtomicBool>,
    pub(crate) audio_status: Option<Arc<Mutex<&'static str>>>,
    pub framebuffer: Framebuffer,
    pub status: String,
    pub connected: bool,
    pub(crate) rdp_playback_status: Arc<Mutex<super::rdp::PlaybackStatus>>,
    pub(crate) received_bytes: Arc<AtomicU64>,
    pub(crate) sent_bytes: Arc<AtomicU64>,
    pub(crate) connected_since: Option<Instant>,
    pub(crate) finished: bool,
    pub(crate) password_retry: bool,
    pub(crate) reconnect_at: Option<Instant>,
    pub(crate) receiving_frame: bool,
    pub(crate) clipboard_too_large: bool,
    pub(crate) clipboard_sent: Arc<AtomicBool>,
    pub(crate) clipboard_unsupported: Arc<AtomicBool>,
    pub(crate) clipboard_text: Option<String>,
    pub(crate) clipboard_images_enabled: Arc<AtomicBool>,
    pub(crate) clipboard_image: Option<super::clipboard_image::ClipboardImage>,
    pub(crate) remote_clipboard_paths: Vec<String>,
    pub(crate) remote_offer_has_non_image: bool,
    pub(crate) remote_clipboard_offer: (u64, usize),
    pub(crate) clipboard_file_download: Option<String>,
    pub(crate) clipboard_image_activity: super::rdp_clipboard::ImageActivity,
    pub(crate) clipboard_file_download_progress: Option<super::rdp_clipboard::RemoteDownloadProgress>,
    pub(crate) vnc_screen: Option<[u8; 16]>,
    pub(crate) vnc_cursor: Option<Arc<egui::ColorImage>>,
    pub(crate) vnc_cursor_hotspot: [usize; 2],
    pub(crate) vnc_cursor_position: Option<[usize; 2]>,
    pub(crate) vnc_cursor_revision: u64,
    pub(crate) rdp_resize_supported: bool,
    pub(crate) rdp_resize_enabled: bool,
    pub(crate) rdp_resize_started: Option<Instant>,
    pub(crate) resize_request: Option<[u32; 2]>,
    pub(crate) trust_prompt: Option<super::trust::Prompt>,
    input: Option<mpsc::SyncSender<Input>>,
    input_overflow: Arc<AtomicBool>,
    stopping: bool,
}

impl Connection {
    pub(crate) fn start(
        host: SshRemoteHost,
        config_path: PathBuf,
        session_password: Option<Zeroizing<String>>,
        ctx: egui::Context,
    ) -> Arc<Mutex<Self>> {
        let reconnect = host
            .vnc
            .as_ref()
            .is_some_and(|profile| profile.auto_reconnect);
        let session_password = Arc::new(Mutex::new(session_password));
        Self::start_worker("Connecting to VNC…", reconnect, ctx, move |state, ctx| {
            let password = session_password.lock().unwrap().clone();
            run(&host, VncLogin::Legacy(&config_path), password, state, ctx)
        })
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn start_protected(
        host: SshRemoteHost,
        authority: Arc<super::session::protected_direct::Client>,
        session_password: Option<Zeroizing<String>>,
        ctx: egui::Context,
    ) -> Arc<Mutex<Self>> {
        let reconnect = host.vnc.as_ref().is_some_and(|profile| profile.auto_reconnect);
        Self::start_worker("Connecting to VNC…", reconnect, ctx, move |state, ctx| {
            let _attempt = authority.claim_attempt()?;
            run(&host, VncLogin::Protected(&authority), session_password.clone(), state, ctx)
        })
    }

    pub(crate) fn start_worker(
        initial_status: &'static str,
        auto_reconnect: bool,
        ctx: egui::Context,
        run: impl Fn(&Arc<Mutex<Self>>, &egui::Context) -> io::Result<()> + Send + 'static,
    ) -> Arc<Mutex<Self>> {
        let state = Arc::new(Mutex::new(Self {
            incoming_audio_muted: Arc::default(),
            audio_status: None,
            framebuffer: Framebuffer::default(),
            status: initial_status.into(),
            connected: false,
            rdp_playback_status: Arc::default(),
            received_bytes: Arc::new(AtomicU64::new(0)),
            sent_bytes: Arc::new(AtomicU64::new(0)),
            connected_since: None,
            finished: false,
            password_retry: false,
            reconnect_at: None,
            receiving_frame: false,
            clipboard_too_large: false,
            clipboard_sent: Arc::new(AtomicBool::new(false)),
            clipboard_unsupported: Arc::new(AtomicBool::new(false)),
            clipboard_text: None,
            clipboard_images_enabled: Arc::default(),
            clipboard_image: None,
            remote_clipboard_paths: Vec::new(),
            remote_offer_has_non_image: false,
            remote_clipboard_offer: (0, 0),
            clipboard_file_download: None,
            clipboard_image_activity: Default::default(),
            clipboard_file_download_progress: None,
            vnc_screen: None,
            vnc_cursor: None,
            vnc_cursor_hotspot: [0; 2],
            vnc_cursor_position: None,
            vnc_cursor_revision: 0,
            rdp_resize_supported: false,
            rdp_resize_enabled: true,
            rdp_resize_started: None,
            resize_request: None,
            trust_prompt: None,
            input: None,
            input_overflow: Arc::new(AtomicBool::new(false)),
            stopping: false,
        }));
        let worker = state.clone();
        std::thread::spawn(move || {
            let jitter = RandomState::new();
            let mut retries = 0;
            loop {
                let result = run(&worker, &ctx);
                let mut state = worker.lock().unwrap();
                if state
                    .connected_since
                    .take()
                    .is_some_and(|since| since.elapsed() >= Duration::from_secs(30))
                {
                    retries = 0;
                }
                let password_retry = result
                    .as_ref()
                    .err()
                    .is_some_and(|error| error.kind() == io::ErrorKind::PermissionDenied);
                let should_retry = should_retry_after(
                    auto_reconnect && !state.stopping,
                    retries,
                    result.as_ref().err().map(io::Error::kind),
                );
                state.connected = false;
                state.input = None;
                state.clipboard_sent = Arc::new(AtomicBool::new(false));
                state.clipboard_unsupported = Arc::new(AtomicBool::new(false));
                state.clipboard_text = None;
                state.clipboard_image = None;
                state.clipboard_image_activity = Default::default();
                state.remote_clipboard_paths.clear();
                state.remote_clipboard_offer = (state.remote_clipboard_offer.0.wrapping_add(1), 0);
                state.clipboard_file_download = None;
                state.clipboard_file_download_progress = None;
                state.clipboard_too_large = false;
                state.vnc_screen = None;
                state.vnc_cursor = None;
                state.vnc_cursor_position = None;
                state.resize_request = None;
                state.rdp_resize_supported = false;
                state.status = result
                    .err()
                    .map_or_else(|| "Session ended".into(), |error| error.to_string());
                state.password_retry = password_retry;
                if !should_retry {
                    state.finished = true;
                    ctx.request_repaint();
                    break;
                }
                let delay = reconnect_delay(retries, jitter.hash_one(retries));
                retries += 1;
                state.reconnect_at = Some(Instant::now() + delay);
                ctx.request_repaint();
                drop(state);

                std::thread::sleep(delay);
                let mut state = worker.lock().unwrap();
                if state.reconnect_at.take().is_none() {
                    state.finished = true;
                    ctx.request_repaint();
                    break;
                }
                state.status = initial_status.into();
                state.password_retry = false;
                state.framebuffer = Framebuffer::default();
                state.received_bytes.store(0, Ordering::Relaxed);
                state.sent_bytes.store(0, Ordering::Relaxed);
                state.receiving_frame = false;
                state.input_overflow = Arc::new(AtomicBool::new(false));
                ctx.request_repaint();
            }
        });
        state
    }

    pub(crate) fn stop(&mut self) {
        self.stopping = true;
        self.reconnect_at = None;
        self.input.take();
        self.input_overflow.store(true, Ordering::Release);
    }

    pub(crate) fn open_input(&mut self) -> (mpsc::Receiver<Input>, Arc<AtomicBool>) {
        let (sender, receiver) = mpsc::sync_channel(256);
        self.input = Some(sender);
        (receiver, self.input_overflow.clone())
    }

    pub(super) fn set_remote_clipboard_paths(&mut self, paths: Vec<String>) -> bool {
        if self.remote_clipboard_paths == paths {
            return false;
        }
        let count = paths.len();
        self.remote_offer_has_non_image = self.remote_clipboard_paths.iter().any(|path| {
            !super::clipboard_image::is_image_file(std::path::Path::new(path))
        });
        self.remote_clipboard_offer = (self.remote_clipboard_offer.0.wrapping_add(1), count);
        self.remote_clipboard_paths = paths;
        true
    }

    pub(crate) fn send_input(&self, event: Input) {
        #[cfg(all(windows, debug_assertions))]
        if self.input.is_none() && matches!(&event, Input::Key { .. } | Input::UnicodeText(_)) {
            super::key_trace::count(super::key_trace::Route::Missing);
        }
        if let Some(input) = &self.input {
            enqueue_input(input, &self.input_overflow, event);
        }
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn input_handle(&self) -> Option<InputHandle> {
        self.input.as_ref().map(|sender| InputHandle {
            sender: sender.clone(),
            overflow: self.input_overflow.clone(),
        })
    }
}

include!("vnc/connection_policy.rs");

enum VncLogin<'a> {
    Legacy(&'a Path),
    #[cfg(target_os = "linux")]
    Protected(&'a super::session::protected_direct::Client),
}

fn run(
    host: &SshRemoteHost,
    login: VncLogin<'_>,
    session_password: Option<Zeroizing<String>>,
    state: &Arc<Mutex<Connection>>,
    ctx: &egui::Context,
) -> io::Result<()> {
    let profile = host
        .vnc
        .as_ref()
        .filter(|p| p.enabled)
        .ok_or_else(|| error("VNC is disabled for this host."))?;
    let username = profile.username.trim();
    if !username.is_empty() && !profile.tunnel_via_ssh {
        return Err(authentication_error(
            "VNC username authentication requires Tunnel via SSH so the credentials stay encrypted.",
        ));
    }
    let password = match session_password {
        Some(password) => Some(password),
        None => match &login {
            VncLogin::Legacy(_) => credentials::load(host, DesktopProtocol::Vnc)
                .map_err(|message| authentication_error(&message))?,
            #[cfg(target_os = "linux")]
            VncLogin::Protected(authority) => authority.vnc_password()?,
        },
    };
    if password.as_ref().is_some_and(|value| value.is_empty()) {
        return Err(authentication_error(
            "The saved VNC password is empty. Update it in the VNC tab.",
        ));
    }
    if username.is_empty() && password.as_ref().is_some_and(|value| value.len() > 8) {
        return Err(error(
            "Classic VNC passwords must be no longer than 8 bytes.",
        ));
    }
    if !username.is_empty()
        && (username.len() > 1024
            || password
                .as_ref()
                .is_none_or(|value| value.is_empty() || value.len() > 4096))
    {
        return Err(authentication_error(
            "VNC username authentication requires a password; the username must be at most 1024 bytes and the password at most 4096 bytes.",
        ));
    }
    let stream: Box<dyn DesktopStream> = if profile.tunnel_via_ssh {
        match &login {
            VncLogin::Legacy(config_path) => tunnel::open(
                host,
                super::probe::tunnel_target_for_session(host, DesktopProtocol::Vnc, profile.port),
                profile.port,
                TUNNEL_HANDSHAKE_TIMEOUT,
                Some(config_path),
            )?,
            #[cfg(target_os = "linux")]
            VncLogin::Protected(authority) => {
                let password = authority.ssh_password()?;
                tunnel::open_with_password(
                    host, authority.target().ok_or_else(|| error("Missing reviewed VNC tunnel target."))?, profile.port,
                    TUNNEL_HANDSHAKE_TIMEOUT, password.as_deref().map(String::as_str),
                )?
            }
        }
    } else {
        Box::new(open_direct(
            host,
            profile.port,
            profile.tcp_user_timeout_secs,
        )?)
    };
    let sent_bytes = state.lock().unwrap().sent_bytes.clone();
    let mut stream = tunnel::count_writes(stream, sent_bytes);
    let mut size = handshake(
        &mut stream,
        profile.shared,
        (!username.is_empty()).then_some(username.as_bytes()),
        password.as_deref().map(String::as_bytes),
        profile.tunnel_via_ssh,
    ).map_err(|err| {
        if profile.tunnel_via_ssh && matches!(err.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset | io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
            error("The SSH tunnel did not reach the VNC server. Check SSH access and whether VNC is listening on the remote loopback address.")
        } else {
            err
        }
    })?;
    drop(password);
    let _audio = if profile.playback_over_ssh {
        match &login {
            VncLogin::Legacy(_) => super::ssh_audio::start(host, state, ctx.clone()),
            #[cfg(target_os = "linux")]
            VncLogin::Protected(authority) => match authority.ssh_password() {
                Ok(password) => super::ssh_audio::start_protected(host, password.as_deref().map(String::as_str), state, ctx.clone()),
                Err(_) => {
                    state.lock().unwrap().audio_status = Some(Arc::new(Mutex::new(
                        "Protected SSH audio credentials are unavailable.",
                    )));
                    None
                }
            },
        }
    } else {
        None
    };
    stream.set_read_timeout(TIMEOUT)?;
    {
        let mut state = state.lock().unwrap();
        state.framebuffer.resize(size).map_err(error)?;
        state.status = if profile.tunnel_via_ssh {
            "Connected · SSH tunnel"
        } else {
            "Connected"
        }
        .into();
        state.connected = true;
        state.connected_since = Some(Instant::now());
    }
    let compact_pixels = use_rgb565(profile.quality, profile.color_depth);
    // RGB565 halves the raw payload. Good and Best retain full color.
    let pixel_format = if compact_pixels {
        [16, 16, 0, 1, 0, 31, 0, 63, 0, 31, 11, 5, 0, 0, 0, 0]
    } else {
        [32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0]
    };
    let mut format_message = [0; 20];
    format_message[4..].copy_from_slice(&pixel_format);
    stream.write_all(&format_message)?;
    let mut encodings = vec![2, 0];
    let mut enabled_encodings = Vec::with_capacity(6);
    for encoding in &profile.encodings {
        let encoding = match encoding {
            Encoding::Zrle => ZRLE,
            Encoding::CopyRect => COPY_RECT,
            Encoding::Raw => RAW,
            Encoding::Tight => TIGHT,
        };
        if !enabled_encodings.contains(&encoding) {
            enabled_encodings.push(encoding);
        }
    }
    if !enabled_encodings
        .iter()
        .any(|encoding| matches!(*encoding, TIGHT | ZRLE | COPY_RECT | RAW))
    {
        enabled_encodings.push(RAW);
    }
    let tight_enabled = enabled_encodings.contains(&TIGHT);
    enabled_encodings.extend(tight_quality_encodings(profile.quality, tight_enabled));
    let cursor_encodings: &[i32] = if profile.show_remote_cursor {
        &[RICH_CURSOR, X_CURSOR, POINTER_POS[0], POINTER_POS[1]]
    } else {
        &[]
    };
    for encoding in cursor_encodings
        .iter()
        .copied()
        .chain([EXTENDED_DESKTOP_SIZE, DESKTOP_SIZE, FENCE_ENCODING, CONTINUOUS_UPDATES_ENCODING])
    {
        if !enabled_encodings.contains(&encoding) {
            enabled_encodings.push(encoding);
        }
    }
    let count = u16::try_from(enabled_encodings.len())
        .map_err(|_| error("Too many VNC encodings were configured."))?;
    encodings.extend_from_slice(&count.to_be_bytes());
    for encoding in enabled_encodings {
        encodings.extend_from_slice(&encoding.to_be_bytes());
    }
    stream.write_all(&encodings)?;
    let writer = Arc::new(Mutex::new(stream.input_socket()?));
    // The Windows toolbar can turn off view-only mode without reconnecting.
    if cfg!(windows) || !profile.view_only {
        let (pending, overflow) = state.lock().unwrap().open_input();
        let writer = writer.clone();
        let clipboard_sent = state.lock().unwrap().clipboard_sent.clone();
        let clipboard_unsupported = state.lock().unwrap().clipboard_unsupported.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            while let Ok(event) = pending.recv() {
                let mut writer = writer.lock().unwrap();
                if overflow.load(Ordering::Acquire) {
                    writer.disconnect();
                    break;
                }
                let unsupported = clipboard_unsupported_reason(&event).is_some();
                match event.write(&mut *writer) {
                    Ok(true) => {
                        clipboard_sent.store(true, Ordering::Relaxed);
                        ctx.request_repaint();
                    }
                    Ok(false) if unsupported => {
                        clipboard_unsupported.store(true, Ordering::Relaxed);
                        ctx.request_repaint();
                    }
                    Ok(false) => {}
                    Err(_) => {
                        writer.disconnect();
                        break;
                    }
                }
            }
        });
    }
    ctx.request_repaint();
    request(&mut *writer.lock().unwrap(), size, false)?;

    let received_bytes = state.lock().unwrap().received_bytes.clone();
    let mut stream = BufReader::with_capacity(
        64 * 1024,
        CountReads {
            stream,
            received_bytes,
        },
    );

    let mut pixels = Vec::new();
    let mut zrle = ZrleDecoder::default();
    let mut tight = TightDecoder::default();
    let mut continuous_supported = false;
    let mut continuous_active = false;
    let mut initial_update_received = false;
    loop {
        let mut kind = [0];
        match stream.read_exact(&mut kind) {
            Ok(()) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(_) => return Err(error("The VNC connection closed.")),
        }
        match kind[0] {
            0 => {
                let mut header = [0; 3];
                stream.read_exact(&mut header)?;
                let count = u16::from_be_bytes([header[1], header[2]]);
                if count > 4096 {
                    return Err(error("The VNC update contains too many rectangles."));
                }
                state.lock().unwrap().receiving_frame = true;
                let mut resized = false;
                #[cfg(debug_assertions)]
                let started = super::stats::decode_started();
                for index in 0..count {
                    if let Some(new_size) = read_rectangle(
                        &mut stream,
                        size,
                        state,
                        &mut pixels,
                        index + 1 == count,
                        compact_pixels,
                        &mut zrle,
                        &mut tight,
                    )? {
                        size = new_size;
                        resized = true;
                    }
                }
                #[cfg(debug_assertions)]
                super::stats::decoded(started);
                state.lock().unwrap().receiving_frame = false;
                initial_update_received = true;
                if !continuous_active || resized {
                    let mut writer = writer.lock().unwrap();
                    if continuous_supported {
                        enable_continuous_updates(&mut *writer, size)?;
                        continuous_active = true;
                    }
                    if !continuous_active || resized {
                        request(&mut *writer, size, !resized)?;
                    }
                }
                ctx.request_repaint();
            }
            CONTINUOUS_UPDATES_MESSAGE => {
                if continuous_active {
                    continuous_active = false;
                    continuous_supported = false;
                    request(&mut *writer.lock().unwrap(), size, true)?;
                } else {
                    continuous_supported = true;
                    // Enabling on TigerVNC clears pending framebuffer requests.
                    if initial_update_received {
                        enable_continuous_updates(&mut *writer.lock().unwrap(), size)?;
                        continuous_active = true;
                    }
                }
            }
            FENCE_MESSAGE => {
                let mut header = [0; 8];
                stream.read_exact(&mut header)?;
                let length = usize::from(header[7]);
                if length > 64 {
                    return Err(error("The VNC server sent an oversized fence."));
                }
                let mut payload = [0; 64];
                stream.read_exact(&mut payload[..length])?;
                if let Some((response, length)) = fence_response(header, &payload[..length]) {
                    writer.lock().unwrap().write_all(&response[..length])?;
                }
            }
            2 => {}
            3 => {
                let mut header = [0; 7];
                stream.read_exact(&mut header)?;
                let size = u32::from_be_bytes(header[3..7].try_into().unwrap());
                let receive = matches!(
                    profile.clipboard,
                    Clipboard::Both | Clipboard::RemoteToLocal
                );
                if !receive || size as usize > CLIPBOARD_LIMIT {
                    discard_clipboard(&mut stream, size)?;
                    if receive {
                        state.lock().unwrap().clipboard_too_large = true;
                        ctx.request_repaint();
                    }
                } else {
                    let mut text = vec![0; size as usize];
                    stream.read_exact(&mut text)?;
                    let text: String = text.into_iter().map(char::from).collect();
                    let paths = remote_file_uri_paths(&text);
                    let mut state = state.lock().unwrap();
                    state.clipboard_text = (!text.is_empty() && paths.is_empty()).then_some(text);
                    state.set_remote_clipboard_paths(paths);
                    drop(state);
                    ctx.request_repaint();
                }
            }
            _ => return Err(error("The VNC server sent an unsupported message.")),
        }
    }
}

include!("vnc/protocol.rs");

include!("vnc/framebuffer.rs");

include!("vnc/tight.rs");

include!("vnc/zrle.rs");

include!("vnc/tests.rs");
