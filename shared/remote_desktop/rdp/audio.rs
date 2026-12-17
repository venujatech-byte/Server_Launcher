const INPUT_POLL_INTERVAL: Duration = Duration::from_millis(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const AUDIO_INPUT_QUEUE: usize = 64;
const MAX_RDP_DAMAGE_REGIONS: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum PlaybackPhase {
    #[default]
    Off,
    WaitingForServer,
    NoCompatibleFormat,
    WaitingForSamples,
    ReceivingSamples,
}

impl PlaybackPhase {
    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::WaitingForServer => "Waiting for the server to offer audio",
            Self::NoCompatibleFormat => "The server offered no compatible audio format",
            Self::WaitingForSamples => "Format negotiated. Waiting for remote audio samples.",
            Self::ReceivingSamples => "Remote audio samples received.",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PlaybackStatus {
    phase: PlaybackPhase,
    default_output_detected: bool,
}

impl PlaybackStatus {
    pub(crate) fn enabled(self) -> bool {
        self.phase != PlaybackPhase::Off
    }

    pub(crate) fn label(self) -> String {
        if self.phase == PlaybackPhase::Off {
            return self.phase.label().into();
        }
        let output = if self.default_output_detected {
            "Default local output detected at connection. Playback is unverified."
        } else {
            "No default local output detected at connection. Check your sound settings."
        };
        format!("{}\n{output}", self.phase.label())
    }
}

#[test]
fn playback_diagnostics_keep_received_samples_when_another_channel_negotiates() {
    use PlaybackPhase::*;
    assert!(NoCompatibleFormat > WaitingForServer);
    assert_eq!(NoCompatibleFormat.max(WaitingForSamples), WaitingForSamples);
    assert_eq!(ReceivingSamples.max(NoCompatibleFormat), ReceivingSamples);
    let status = PlaybackStatus {
        phase: ReceivingSamples,
        default_output_detected: false,
    };
    assert!(status.label().contains("No default local output detected"));
}

#[derive(Debug, Clone)]
struct SharedPlayback {
    backend: Arc<Mutex<ironrdp_rdpsnd_native::cpal::RdpsndBackend>>,
    formats: Arc<[AudioFormat]>,
    muted: Arc<AtomicBool>,
    status: Arc<Mutex<PlaybackStatus>>,
    ctx: egui::Context,
}

impl SharedPlayback {
    fn new(status: Arc<Mutex<PlaybackStatus>>, muted: Arc<AtomicBool>, ctx: egui::Context) -> Self {
        use ironrdp_rdpsnd_native::{Direction, list_devices};
        let default_output_detected = list_devices(Direction::Output)
            .iter()
            .any(|device| device.is_default);
        *status.lock().unwrap() = PlaybackStatus {
            phase: PlaybackPhase::WaitingForServer,
            default_output_detected,
        };
        let backend = ironrdp_rdpsnd_native::cpal::RdpsndBackend::new();
        let formats = backend.get_formats().to_vec().into();
        Self {
            backend: Arc::new(Mutex::new(backend)),
            formats,
            muted,
            status,
            ctx,
        }
    }

    fn advance_status(&self, next: PlaybackPhase) {
        let mut status = self.status.lock().unwrap();
        if next > status.phase {
            status.phase = next;
            self.ctx.request_repaint();
        }
    }

    fn with_backend<T>(
        &self,
        f: impl FnOnce(&mut ironrdp_rdpsnd_native::cpal::RdpsndBackend) -> T,
    ) -> T {
        f(&mut self.backend.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl RdpsndClientHandler for SharedPlayback {
    fn get_flags(&self) -> AudioFormatFlags {
        self.with_backend(|backend| backend.get_flags())
    }

    fn get_formats(&self) -> &[AudioFormat] {
        &self.formats
    }

    fn choose_formats(&self, formats: &[AudioFormat]) -> Vec<AudioFormat> {
        let selected = self.with_backend(|backend| backend.choose_formats(formats));
        self.advance_status(if selected.is_empty() {
            PlaybackPhase::NoCompatibleFormat
        } else {
            PlaybackPhase::WaitingForSamples
        });
        selected
    }

    fn wave(&mut self, format: &AudioFormat, timestamp: u32, data: Cow<'_, [u8]>) {
        if !data.is_empty() {
            self.advance_status(PlaybackPhase::ReceivingSamples);
        }
        self.with_backend(|backend| {
            if self.muted.load(Ordering::Relaxed) {
                backend.close();
            } else {
                backend.wave(format, timestamp, data);
            }
        });
    }

    fn playback_latency(&self) -> Duration {
        self.with_backend(|backend| backend.playback_latency())
    }

    fn set_volume(&mut self, volume: VolumePdu) {
        self.with_backend(|backend| backend.set_volume(volume));
    }

    fn set_pitch(&mut self, pitch: PitchPdu) {
        self.with_backend(|backend| backend.set_pitch(pitch));
    }

    fn close(&mut self) {
        self.with_backend(ironrdp_rdpsnd_native::cpal::RdpsndBackend::close);
    }
}

fn audio_clock() -> Clock {
    let origin = Instant::now();
    Box::new(move || origin.elapsed())
}

struct AudioInputListener {
    sender: SyncSender<(DynamicChannelId, Vec<ironrdp::svc::SvcMessage>)>,
}

impl DvcChannelListener for AudioInputListener {
    fn channel_name(&self) -> &str {
        ironrdp_rdpeai::CHANNEL_NAME
    }

    fn create(&mut self, _: DynamicChannelId) -> Option<Box<dyn DvcClientProcessor>> {
        let sender = self.sender.clone();
        Some(Box::new(ironrdp_rdpeai::client::RdpeaiClient::new(
            Box::new(ironrdp_rdpsnd_native::capture::RdpeaiCaptureBackend::new()),
            Box::new(move |channel_id, messages| {
                sender.try_send((channel_id, messages)).map_err(|_| {
                    ironrdp::pdu::pdu_other_err!("RDP microphone send queue is full")
                })?;
                Ok(())
            }),
        )))
    }
}

pub(crate) fn start(
    host: SshRemoteHost,
    config_path: PathBuf,
    options: RuntimeOptions,
    monitor_size: Option<[u32; 2]>,
    fit_window_size: Option<[u32; 2]>,
    session_password: Option<Zeroizing<String>>,
    ctx: egui::Context,
) -> Arc<Mutex<Connection>> {
    let reconnect = host
        .rdp
        .as_ref()
        .is_some_and(|profile| profile.auto_reconnect);
    let session_password = Arc::new(Mutex::new(session_password));
    Connection::start_worker("Connecting to RDP…", reconnect, ctx, move |state, ctx| {
        let password = session_password.lock().unwrap().clone();
        run(
            &host,
            ConnectionLogin::Legacy { path: &config_path, password },
            &options,
            monitor_size,
            fit_window_size,
            state,
            ctx,
        )
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn start_protected(
    host: SshRemoteHost,
    authority: Arc<super::session::protected_direct::Client>,
    options: RuntimeOptions,
    monitor_size: Option<[u32; 2]>,
    fit_window_size: Option<[u32; 2]>,
    password: Option<Arc<Zeroizing<String>>>,
    ctx: egui::Context,
) -> Arc<Mutex<Connection>> {
    let reconnect = host.rdp.as_ref().is_some_and(|profile| profile.auto_reconnect);
    Connection::start_worker("Connecting to RDP…", reconnect, ctx, move |state, ctx| {
        run(&host, ConnectionLogin::Protected { authority: &authority, password: password.as_deref() },
            &options, monitor_size, fit_window_size, state, ctx)
    })
}

fn error(message: &str) -> io::Error {
    io::Error::other(message)
}

fn authentication_error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

struct NoKdc;

impl sspi::network_client::NetworkClient for NoKdc {
    fn send(&self, _: &sspi::generator::NetworkRequest) -> sspi::Result<Vec<u8>> {
        Err(sspi::Error::new(
            sspi::ErrorKind::UnsupportedFunction,
            "This viewer does not contact a Kerberos KDC.",
        ))
    }
}
