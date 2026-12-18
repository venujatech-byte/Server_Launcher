//! The blocking IronRDP client runs inside the isolated viewer process.

use super::{
    credentials::{self, DesktopProtocol},
    framebuffer::Region,
    profile::{Audio, Clipboard, Quality, RdpColorProfile, RdpProfile, RdpSecurity, Resolution},
    trust::{LegacyPinStore, Verifier},
    tunnel::{self, DesktopStream, InputSocket},
    vnc::{Connection, Input},
};
use crate::config::SshRemoteHost;
#[cfg(debug_assertions)]
use super::rdp_clipboard::trace;
use ironrdp::{
    cliprdr::{
        pdu::{ClipboardFormat, ClipboardFormatId},
        CliprdrClient,
    },
    connector::{self, connection_activation::ConnectionActivationState, sspi, Sequence},
    core::WriteBuf,
    displaycontrol::{
        client::DisplayControlClient,
        pdu::{DisplayControlMonitorLayout, DisplayControlPdu, MonitorLayoutEntry},
    },
    dvc::{DrdynvcClient, DvcChannelListener, DvcClientProcessor, DynamicChannelId},
    graphics::image_processing::PixelFormat,
    pdu::{
        gcc::KeyboardType,
        rdp::{
            capability_sets::MajorPlatformType,
            client_info::{CompressionType, PerformanceFlags, TimezoneInfo},
        },
    },
    rdpsnd::{
        client::{
            Clock, RdpsndClientHandler, RdpsndDvcState, DVC_CHANNEL_NAME, LOSSY_DVC_CHANNEL_NAME,
        },
        pdu::{AudioFormat, AudioFormatFlags, PitchPdu, QualityMode, VolumePdu},
    },
    session::{image::DecodedImage, ActiveStageBuilder, ActiveStageOutput},
};
use ironrdp_blocking::Framed;
use ironrdp_egfx::client::{GraphicsPipelineClient, GraphicsPipelineHandler};
use ironrdp_egfx::decode::H264Decoder;
use std::{
    borrow::Cow,
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex, PoisonError,
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[path = "rdp/tls.rs"]
pub(super) mod tls;
#[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
#[path = "rdp/launch_fixture.rs"]
pub(crate) mod launch_fixture;
#[cfg(target_os = "linux")]
#[path = "rdp/pin_binding.rs"]
pub(crate) mod pin_binding;

include!("rdp/audio.rs");

#[derive(Clone)]
pub(crate) struct RuntimeOptions {
    pub clipboard_image_limit_bytes: usize,
    pub image_send_gate: Arc<super::clipboard_image::ImageSendGate>,
    pub h264_library_path: Option<PathBuf>,
}

fn run(
    host: &SshRemoteHost,
    mut login: ConnectionLogin<'_>,
    options: &RuntimeOptions,
    monitor_size: Option<[u32; 2]>,
    fit_window_size: Option<[u32; 2]>,
    state: &Arc<Mutex<Connection>>,
    ctx: &egui::Context,
) -> io::Result<()> {
    let profile = host
        .rdp
        .as_ref()
        .filter(|p| p.enabled)
        .ok_or_else(|| error("RDP is disabled for this host."))?;
    let _ = rustls::crypto::ring::default_provider().install_default();
    let use_egfx = bitmap_quality(profile).0 != 8;
    let max_clipboard_image_bytes = options.clipboard_image_limit_bytes;
    let h264_decoder = if use_egfx {
        options
            .h264_library_path
            .as_ref()
            .map(|path| {
                ironrdp_egfx::decode::OpenH264Decoder::from_library_path(path)
                    .map(|decoder| Box::new(decoder) as Box<dyn H264Decoder>)
                    .map_err(|_| {
                        error(
                            "The selected OpenH264 library is unsupported or could not be loaded.",
                        )
                    })
            })
            .transpose()?
    } else {
        None
    };
    let avc_enabled = h264_decoder.is_some();
    let claim = login.claim_attempt()?;
    let config_path = login.legacy_path();
    let pin = login.pin_for_negotiation(host)?;
    let review: Option<Arc<ConnectReview>> = config_path.is_none().then(Arc::default);
    let password = login.legacy_password(host)?;
    let hostname = host.host.trim().trim_matches(['[', ']']);
    let server_name = rustls::pki_types::ServerName::try_from(hostname.to_owned())
        .map_err(|_| error("The saved RDP host is not a valid TLS name."))?;

    let (socket, local_addr): (Box<dyn DesktopStream>, SocketAddr) =
        if !profile.gateway.trim().is_empty() {
            let password = password.as_ref().ok_or_else(|| error("The protected session cannot use an RD Gateway."))?;
            if profile.tunnel_via_ssh {
                return Err(error(
                    "RD Gateway and Tunnel via SSH cannot be used together.",
                ));
            }
            open_gateway(
                &profile.gateway,
                hostname,
                profile.port,
                if profile.same_username_as_ssh {
                    &host.user
                } else {
                    &profile.username
                },
                &profile.domain,
                password,
            )?
        } else if profile.tunnel_via_ssh {
            let socket = match &login {
                ConnectionLogin::Legacy { path, .. } => tunnel::open(
                    host,
                    super::probe::tunnel_target_for_session(host, DesktopProtocol::Rdp, profile.port),
                    profile.port, CONNECT_TIMEOUT, Some(path),
                )?,
                #[cfg(target_os = "linux")]
                ConnectionLogin::Protected { authority, .. } => {
                    let target = authority.target().ok_or_else(|| error("Missing protected SSH route."))?;
                    let secret = authority.ssh_password()?;
                    tunnel::open_with_password(host, target, profile.port, CONNECT_TIMEOUT, secret.as_ref().map(|value| value.as_str()))?
                }
            };
            (
                socket,
                SocketAddr::from(([127, 0, 0, 1], 0)),
            )
        } else {
            direct_transport(hostname, profile.port)?
        };
    let sent_bytes = state.lock().unwrap().sent_bytes.clone();
    let socket = tunnel::count_writes(socket, sent_bytes);
    let framed = Framed::new(socket);
    let mut connector =
        connector::ClientConnector::new(
            match &password {
                Some(password) => config(host, profile, password, monitor_size, fit_window_size),
                None => config_before_login(profile, monitor_size, fit_window_size),
            },
            local_addr,
        );
    if let Some(cluster_data) = administrative_cluster_data(profile.admin_session) {
        connector = connector.with_cluster_data(cluster_data);
    }
    let drives_attached = super::rdp_drives::attach(&mut connector, profile)?;
    if profile.clipboard != Clipboard::Off {
        let image_gate = state.lock().unwrap().clipboard_images_enabled.clone();
        connector.attach_static_channel(CliprdrClient::new(Box::new(
            super::rdp_clipboard::ClipboardBackend::new(
                matches!(profile.clipboard, Clipboard::Both | Clipboard::RemoteToLocal),
                matches!(profile.clipboard, Clipboard::Both | Clipboard::LocalToRemote),
                max_clipboard_image_bytes,
            ).with_image_gates(image_gate, options.image_send_gate.clone()),
        )));
    }
    // An SSH audio stream is independent of the RDP sound channels.
    let playback = if profile.audio == Audio::Local {
        let (status, muted) = {
            let connection = state.lock().unwrap();
            (connection.rdp_playback_status.clone(), connection.incoming_audio_muted.clone())
        };
        let playback = SharedPlayback::new(status, muted, ctx.clone());
        connector.attach_static_channel(ironrdp::rdpsnd::client::Rdpsnd::new(Box::new(
            playback.clone(),
        )));
        if !drives_attached {
            connector.attach_static_channel(ironrdp::rdpdr::Rdpdr::new(
                Box::new(ironrdp::rdpdr::NoopRdpdrBackend),
                "ServerLauncher".into(),
            ));
        }
        Some(playback)
    } else {
        None
    };
    let max_monitor_area = Arc::new(AtomicU64::new(0));
    let server_limit = max_monitor_area.clone();
    let resize_state = state.clone();
    let resize_ctx = ctx.clone();
    let multi_monitor = profile.multi_monitor;
    let [desktop_width, desktop_height] =
        initial_dimensions(profile, monitor_size, fit_window_size).map(u32::from);
    let mut drdynvc = DrdynvcClient::new();
    if let Some(playback) = playback {
        let state = RdpsndDvcState::new(Box::new(playback))
            .with_quality_mode(QualityMode::Dynamic)
            .with_clock(audio_clock());
        let lossy = state.clone();
        drdynvc = drdynvc
            .with_dynamic_channel_factory(DVC_CHANNEL_NAME, move || state.channel())
            .with_dynamic_channel_factory(LOSSY_DVC_CHANNEL_NAME, move || lossy.lossy_channel());
    }
    let (audio_input_tx, audio_input_rx) = mpsc::sync_channel(AUDIO_INPUT_QUEUE);
    if profile.mic {
        drdynvc = drdynvc.with_listener(AudioInputListener {
            sender: audio_input_tx,
        });
    }
    if use_egfx {
        drdynvc = drdynvc.with_dynamic_channel(GraphicsPipelineClient::new(
            Box::new(EgfxHandler {
                color_profile: profile.color_profile.unwrap_or_default(),
                avc_enabled,
            }),
            h264_decoder,
        ));
    }
    drdynvc = drdynvc.with_dynamic_channel(DisplayControlClient::new(move |capabilities| {
        let limit = capabilities.max_monitor_area();
        server_limit.store(limit, Ordering::Release);
        resize_state.lock().unwrap().rdp_resize_supported = limit != 0;
        resize_ctx.request_repaint();
        let layout = if multi_monitor {
            dual_monitor_layout(desktop_width, desktop_height, limit)
        } else {
            None
        };
        if multi_monitor && layout.is_none() {
            resize_state.lock().unwrap().status =
                "The RDP server did not report enough display area for two monitors.".into();
        }
        Ok(layout
            .map(|layout| {
                let pdu: DisplayControlPdu = layout.into();
                vec![Box::new(pdu) as ironrdp::dvc::DvcMessage]
            })
            .unwrap_or_default())
    }));
    connector.attach_static_channel(drdynvc);
    drop(password);
    let secure = tls::negotiate(
        framed, &mut connector, server_name,
        |provider| Ok(Arc::new(match config_path {
            Some(path) => Verifier::new(LegacyPinStore::new(path, host), provider, state.clone(), ctx.clone()),
            #[cfg(target_os = "linux")]
            None => {
                let ConnectionLogin::Protected { authority, .. } = &login else { return Err(error("Missing protected RDP owner.")); };
                let host_label = if hostname.contains(':') { format!("[{hostname}]") } else { hostname.to_owned() };
                let prompt = super::trust::VaultPrompt {
                    endpoint: format!("{host_label}:{}", profile.port),
                    current_fingerprint: pin.clone(),
                };
                let result = review.as_ref().ok_or_else(|| error("Missing protected RDP review state."))?;
                Verifier::with_vault_review(VaultPins {
                    authority: Arc::clone(authority), previous: pin.clone(),
                    result: result.clone(), ticket: Mutex::new(None),
                }, provider, state.clone(), ctx.clone(), prompt)
            }
            #[cfg(not(target_os = "linux"))]
            None => return Err(error("RDP certificate trust is not available for this connection.")),
        })),
        |config| {
            // A freshly saved digest takes precedence over the remembered
            // digest, which was intentionally changed by this exact review.
            let authorized = review.as_ref().and_then(|result| result.approved.get())
                .map(String::as_str).or(pin.as_deref());
            login.release_after_tls(config, host, profile, authorized)
        },
    );
    if secure.is_err() && review.as_ref().is_some_and(|result| {
        result.approved.get().is_none()
            && (pin.is_none() || result.requested.load(Ordering::Acquire))
    }) {
        // A cancelled or failed review is terminal for this attempt. Automatic
        // reconnect must not keep reopening a trust request the user did not accept.
        state.lock().unwrap().stop();
    }
    let (upgrade, mut framed, binding) = secure?;
    drop(claim);
    #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
    if launch_fixture::active() {
        return launch_fixture::stop_before_credssp(&connector.config);
    }
    let result = ironrdp_blocking::connect_finalize(
        upgrade, connector, &mut framed, &mut NoKdc,
        hostname.to_owned().into(), binding, None,
    ).map_err(|_| authentication_error("RDP login failed. Check the username, domain, password, and Remote Desktop permissions."))?
        .into_connected()
        .map_err(|_| error("The RDP server requested a session redirect that this client does not support."))?;

    let mut width = result.desktop_size.width;
    let mut height = result.desktop_size.height;
    let activation_factory = result.activation_factory;
    let compression_type = result.compression_type;
    let (input, overflow) = {
        let mut shared = state.lock().unwrap();
        shared
            .framebuffer
            .resize([width.into(), height.into()])
            .map_err(error)?;
        shared.connected = true;
        shared.connected_since = Some(Instant::now());
        shared.status = if profile.tunnel_via_ssh {
            "Connected · TLS verified · SSH tunnel"
        } else {
            "Connected · TLS verified"
        }
        .into();
        shared.open_input()
    };
    let _ssh_audio = if profile.audio == Audio::Ssh {
        if profile.username.trim().is_empty() || profile.username.trim() == host.user.trim() {
            match &login {
                ConnectionLogin::Legacy { .. } => super::ssh_audio::start(host, state, ctx.clone()),
                #[cfg(target_os = "linux")]
                ConnectionLogin::Protected { authority, .. } => match authority.ssh_password() {
                    Ok(secret) => super::ssh_audio::start_protected(host, secret.as_ref().map(|value| value.as_str()), state, ctx.clone()),
                    Err(_) => {
                        state.lock().unwrap().audio_status = Some(Arc::new(Mutex::new(
                            "Protected SSH audio credentials are unavailable.",
                        )));
                        None
                    }
                }
            }
        } else {
            state.lock().unwrap().audio_status = Some(Arc::new(Mutex::new(
                "SSH audio requires the same SSH and RDP username.",
            )));
            None
        }
    } else {
        None
    };
    ctx.request_repaint();
    let mut image = DecodedImage::new(PixelFormat::RgbA32, width, height);
    let mut stage = ActiveStageBuilder {
        static_channels: result.static_channels,
        user_channel_id: result.user_channel_id,
        io_channel_id: result.io_channel_id,
        message_channel_id: result.message_channel_id,
        share_id: result.share_id,
        compression_type,
        enable_server_pointer: result.enable_server_pointer,
        pointer_software_rendering: result.pointer_software_rendering,
    }
    .build();

    framed
        .get_inner()
        .0
        .sock
        .set_read_timeout(INPUT_POLL_INTERVAL)?;
    let mut encoder = super::rdp_input::Encoder::default();
    let mut events = Vec::with_capacity(64);
    let mut dirty_regions = Vec::with_capacity(8);
    let mut converted_damage = Vec::new();
    let mut merged_damage = Vec::with_capacity(8);
    let mut waiting_for_resized_frame = false;
    let mut damage_batch_started = None;
    let mut proposed_resize = None;
    let mut pending_clipboard_offer = None;
    let received_bytes = state.lock().unwrap().received_bytes.clone();
    loop {
        for (channel_id, messages) in audio_input_rx.try_iter().take(8) {
            let batch = ironrdp::dvc::DvcMessageBatch::try_new(channel_id, messages)
                .map_err(|_| error("Could not validate RDP microphone data."))?;
            let packet = stage
                .encode_dvc_messages(batch.into_messages())
                .map_err(|_| error("Could not encode RDP microphone data."))?;
            framed.write_all(&packet)?;
        }
        if overflow.load(Ordering::Acquire) {
            return Err(error(
                "The RDP input queue is full. The session was closed to release held inputs.",
            ));
        }
        let (resize_enabled, requested_size) = {
            let mut state = state.lock().unwrap();
            (state.rdp_resize_enabled, state.resize_request.take())
        };
        if resize_enabled {
            if let Some(size) = requested_size {
                proposed_resize = Some((size, Instant::now()));
            }
            if let Some(([desired_width, desired_height], changed)) = proposed_resize {
                let max = max_monitor_area.load(Ordering::Acquire);
                let current = [u32::from(width), u32::from(height)];
                if [desired_width, desired_height] == current {
                    proposed_resize = None;
                } else if max != 0 && changed.elapsed() >= Duration::from_millis(180) {
                    let size = fit_server_limit(desired_width, desired_height, max);
                    if let Some([new_width, new_height]) = size {
                        if let Some(packet) = stage.encode_resize(new_width, new_height, None, None)
                        {
                            let bytes = packet
                                .map_err(|_| error("Could not encode RDP desktop resize."))?;
                            framed.write_all(&bytes)?;
                            state.lock().unwrap().rdp_resize_started = Some(Instant::now());
                            ctx.request_repaint();
                            proposed_resize = None;
                        }
                    } else {
                        proposed_resize = None;
                    }
                }
            }
        } else {
            proposed_resize = None;
        }
        events.clear();
        // The server needs an initial format list even when the host clipboard is empty.
        let (request_initial_list, clipboard_ready) = stage
            .get_svc_processor_mut::<CliprdrClient>()
            .and_then(|channel| channel.downcast_backend_mut::<super::rdp_clipboard::ClipboardBackend>())
            .map_or((false, None), |clipboard| {
                (clipboard.take_initial_format_list(), Some(clipboard.ready))
            });
        if request_initial_list {
            if let Some(channel) = stage.get_svc_processor_mut::<CliprdrClient>() {
                if let Ok(offer) = channel.initiate_copy(&[]) {
                    if let Ok(packet) = stage.process_svc_processor_messages(offer) {
                        framed.write_all(&packet)?;
                    }
                }
            }
        }

        let initial_offer = if clipboard_ready == Some(true) {
            pending_clipboard_offer.take()
        } else {
            None
        };
        for event in initial_offer.into_iter().chain(input.try_iter().take(32)) {
            if matches!(&event, Input::ClipboardImage(_, epoch) if !options.image_send_gate.accepts(*epoch)) {
                continue;
            }
            if clipboard_ready == Some(false)
                && matches!(&event, Input::ClipboardText(_) | Input::ClipboardImage(..) | Input::ClipboardFiles(_))
            {
                #[cfg(debug_assertions)]
                if matches!(&event, Input::ClipboardImage(..)) {
                    trace(format_args!("image queued before ready"));
                }
                pending_clipboard_offer = Some(event);
                continue;
            }
            if let Input::DownloadClipboardFiles { directory, revision } = &event {
                if matches!(profile.clipboard, Clipboard::Both | Clipboard::RemoteToLocal) {
                    if let Some(clipboard) = stage
                        .get_svc_processor_mut::<CliprdrClient>()
                        .and_then(|channel| {
                            channel.downcast_backend_mut::<
                                super::rdp_clipboard::ClipboardBackend,
                            >()
                        })
                    {
                        let (current_revision, count) = clipboard.remote_file_offer();
                        if current_revision == *revision && count > 0 {
                            clipboard.start_remote_download(directory.clone());
                        } else {
                            state.lock().unwrap().clipboard_file_download = Some(
                                "The remote clipboard offer changed. Copy the files again and retry.".into(),
                            );
                            ctx.request_repaint();
                        }
                    }
                }
            } else if matches!(&event, Input::CancelClipboardDownload) {
                if let Some(clipboard) = stage
                    .get_svc_processor_mut::<CliprdrClient>()
                    .and_then(|channel| {
                        channel.downcast_backend_mut::<super::rdp_clipboard::ClipboardBackend>()
                    })
                {
                    clipboard.cancel_remote_download("Clipboard download cancelled.");
                }
            } else if let Input::ClipboardFiles(paths) = &event {
                if matches!(
                    profile.clipboard,
                    Clipboard::Both | Clipboard::LocalToRemote
                ) {
                    let (shared_paths, descriptors) =
                        super::rdp_clipboard::shared_file_descriptors(paths);
                    if let Some(channel) = stage.get_svc_processor_mut::<CliprdrClient>() {
                        if let Some(clipboard) =
                            channel.downcast_backend_mut::<super::rdp_clipboard::ClipboardBackend>()
                        {
                            clipboard.set_local_files(shared_paths);
                            let offer = if descriptors.is_empty() {
                                channel.initiate_copy(&[])
                            } else {
                                channel.initiate_file_copy(descriptors)
                            };
                            if let Ok(offer) = offer {
                                if let Ok(packet) = stage.process_svc_processor_messages(offer) {
                                    framed.write_all(&packet)?;
                                }
                            }
                        }
                    }
                }
            } else if let Input::ClipboardText(text) = &event {
                if matches!(
                    profile.clipboard,
                    Clipboard::Both | Clipboard::LocalToRemote
                ) && !text.contains('\0')
                    && text.encode_utf16().count() < super::vnc::CLIPBOARD_LIMIT / 2
                {
                    if let Some(channel) = stage.get_svc_processor_mut::<CliprdrClient>() {
                        if let Some(clipboard) =
                            channel.downcast_backend_mut::<super::rdp_clipboard::ClipboardBackend>()
                        {
                            clipboard.set_local_text(text.clone());
                            if let Ok(offer) = channel.initiate_copy(&[ClipboardFormat::new(
                                ClipboardFormatId::CF_UNICODETEXT,
                            )]) {
                                if let Ok(packet) = stage.process_svc_processor_messages(offer) {
                                    framed.write_all(&packet)?;
                                }
                            }
                        }
                    }
                }
            } else if let Input::ClipboardImage(image, epoch) = event {
                #[cfg(debug_assertions)]
                trace(format_args!("local image received channel_ready={clipboard_ready:?} direction={:?}", profile.clipboard));
                if matches!(
                    profile.clipboard,
                    Clipboard::Both | Clipboard::LocalToRemote
                ) {
                    if let Some(channel) = stage.get_svc_processor_mut::<CliprdrClient>() {
                        if let Some(clipboard) = channel.downcast_backend_mut::<super::rdp_clipboard::ClipboardBackend>() {
                            if !clipboard.offer_local_image(image, epoch) {
                                continue;
                            }
                            if let Ok(offer) = channel.initiate_copy(&super::rdp_clipboard::image_formats()) {
                                if let Ok(packet) = stage.process_svc_processor_messages(offer) {
                                    framed.write_all(&packet)?;
                                    #[cfg(debug_assertions)]
                                    trace(format_args!("image offer sent: PNG DIB DIBV5"));
                                }
                            }
                        }
                    }
                }
            } else {
                encoder.encode(event, &mut events);
            }
        }
        if !events.is_empty() {
            let frames = stage
                .process_fastpath_input(&mut image, &events)
                .map_err(|_| error("Could not encode RDP input."))?;
            for frame in frames {
                if let ActiveStageOutput::ResponseFrame(bytes) = frame {
                    framed.write_all(&bytes)?;
                }
            }
        }
        let clipboard_messages = stage
            .get_svc_processor_mut::<CliprdrClient>()
            .and_then(|channel| {
                channel.downcast_backend_mut::<super::rdp_clipboard::ClipboardBackend>()
            })
            .map(|clipboard| {
                let received = clipboard.received.take();
                let received_image = clipboard.received_image.take();
                let reply = clipboard.take_reply();
                let file_response = clipboard.take_file_response();
                let remote_file_request = clipboard.take_remote_file_request();
                let request_format = if clipboard.ready {
                    clipboard.request_format()
                } else {
                    None
                };
                (
                    received,
                    received_image,
                    reply,
                    file_response,
                    remote_file_request,
                    request_format,
                    clipboard.receiving_image(),
                    clipboard.remote_file_offer(),
                    clipboard.remote_offer_has_non_image(),
                    clipboard.remote_download_progress(),
                    clipboard.take_remote_download_result(),
                )
            });
        if let Some((
            received,
            received_image,
            reply,
            file_response,
            remote_file_request,
            request_format,
            mut receiving_image,
            remote_file_offer,
            remote_offer_has_non_image,
            download_progress,
            download_result,
        )) = clipboard_messages
        {
            if let Some(text) = received {
                state.lock().unwrap().clipboard_text = Some(text);
                ctx.request_repaint();
            }
            if let Some(image) = received_image {
                state.lock().unwrap().clipboard_image = Some(image);
                ctx.request_repaint();
            }
            let sent_clipboard = reply.as_ref().is_some_and(|(reply, _)| !reply.is_error());
            let image_reply = reply.as_ref().is_some_and(|(_, image)| *image);
            #[cfg(debug_assertions)]
            let had_reply = reply.is_some();
            let response = reply.and_then(|(reply, _)| {
                stage
                    .get_svc_processor_mut::<CliprdrClient>()?
                    .submit_format_data(reply)
                    .ok()
            });
            if let Some(packet) = response
                .and_then(|message| stage.process_svc_processor_messages(message).ok())
            {
                if image_reply {
                    let mut state = state.lock().unwrap();
                    state.clipboard_image_activity.sending = Some(Instant::now());
                    state.clipboard_image_activity.sent = None;
                    ctx.request_repaint();
                }
                framed.write_all(&packet)?;
                #[cfg(debug_assertions)]
                trace(format_args!("format reply submitted ok={sent_clipboard}"));
                if sent_clipboard {
                    let mut state = state.lock().unwrap();
                    state.clipboard_sent.store(true, Ordering::Relaxed);
                    if image_reply {
                        state.clipboard_image_activity.sending = None;
                        state.clipboard_image_activity.sent = Some(Instant::now());
                    }
                    ctx.request_repaint();
                }
            } else if cfg!(debug_assertions) {
                #[cfg(debug_assertions)]
                if had_reply {
                    trace(format_args!("reply not submitted"));
                }
            }
            let file_response = file_response.and_then(|response| {
                stage
                    .get_svc_processor_mut::<CliprdrClient>()?
                    .submit_file_contents(response)
                    .ok()
            });
            if let Some(packet) = file_response
                .and_then(|message| stage.process_svc_processor_messages(message).ok())
            {
                framed.write_all(&packet)?;
            }
            let remote_file_request = remote_file_request.and_then(|request| {
                stage
                    .get_svc_processor_mut::<CliprdrClient>()?
                    .request_file_contents(request)
                    .ok()
            });
            if let Some(packet) = remote_file_request
                .and_then(|message| stage.process_svc_processor_messages(message).ok())
            {
                framed.write_all(&packet)?;
            }
            if let Some(format) = request_format {
                let request = stage
                    .get_svc_processor_mut::<CliprdrClient>()
                    .and_then(|channel| channel.initiate_paste(format).ok());
                if let Some(packet) = request
                    .and_then(|message| stage.process_svc_processor_messages(message).ok())
                {
                    framed.write_all(&packet)?;
                } else if let Some(clipboard) = stage
                    .get_svc_processor_mut::<CliprdrClient>()
                    .and_then(|channel| {
                        channel.downcast_backend_mut::<super::rdp_clipboard::ClipboardBackend>()
                    })
                {
                    clipboard.cancel_request();
                    receiving_image = clipboard.receiving_image();
                }
            }
            let mut state = state.lock().unwrap();
            if state.clipboard_image_activity.receiving.is_some() != receiving_image {
                state.clipboard_image_activity.receiving = receiving_image.then(Instant::now);
                ctx.request_repaint();
            }
            if state.remote_clipboard_offer != remote_file_offer {
                state.remote_clipboard_offer = remote_file_offer;
                state.remote_offer_has_non_image = remote_offer_has_non_image;
                ctx.request_repaint();
            }
            state.clipboard_file_download_progress = download_progress;
            if download_result.is_some() {
                state.clipboard_file_download = download_result;
                ctx.request_repaint();
            }
        }
        let (action, payload) = match framed.read_pdu() {
            Ok(frame) => frame,
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(_) => return Err(error("The RDP connection closed.")),
        };
        received_bytes.fetch_add(payload.len() as u64, Ordering::Relaxed);
        #[cfg(debug_assertions)]
        super::stats::bytes(payload.len());
        #[cfg(debug_assertions)]
        let started = super::stats::decode_started();
        let outputs = stage
            .process(&mut image, action, &payload, framed.last_read_at())
            .map_err(|_| error("The RDP server sent an unsupported or invalid update."))?;
        #[cfg(debug_assertions)]
        super::stats::decoded(started);
        for output in outputs {
            match output {
                ActiveStageOutput::ResponseFrame(frame) => framed.write_all(&frame)?,
                ActiveStageOutput::GraphicsUpdate(rect) => {
                    let [x, y, right, bottom] =
                        [rect.left, rect.top, rect.right, rect.bottom].map(usize::from);
                    if right < x
                        || bottom < y
                        || right >= usize::from(width)
                        || bottom >= usize::from(height)
                    {
                        return Err(error("The RDP server reported invalid framebuffer damage."));
                    }
                    let region = Region {
                        origin: [x, y],
                        size: [right - x + 1, bottom - y + 1],
                    };
                    dirty_regions.push(region);
                }
                ActiveStageOutput::Terminate(_) => {
                    return Err(error("The RDP server ended the session."))
                }
                ActiveStageOutput::DeactivateAll => {
                    state.lock().unwrap().rdp_resize_started = Some(Instant::now());
                    ctx.request_repaint();
                    publish_damage(
                        &mut dirty_regions,
                        &image,
                        width,
                        height,
                        state,
                        ctx,
                        &mut converted_damage,
                        &mut merged_damage,
                    )?;
                    let mut activation = activation_factory.create();
                    framed
                        .get_inner()
                        .0
                        .sock
                        .set_read_timeout(CONNECT_TIMEOUT)?;
                    let mut output = WriteBuf::new();
                    let deadline = Instant::now() + CONNECT_TIMEOUT;
                    loop {
                        if let ConnectionActivationState::Finalized {
                            desktop_size,
                            share_id,
                            enable_server_pointer,
                            pointer_software_rendering,
                            static_channel_chunk_size,
                            ..
                        } = activation.connection_activation_state()
                        {
                            width = desktop_size.width;
                            height = desktop_size.height;
                            state
                                .lock()
                                .unwrap()
                                .framebuffer
                                .reset([width.into(), height.into()])
                                .map_err(error)?;
                            image = DecodedImage::new(PixelFormat::RgbA32, width, height);
                            waiting_for_resized_frame = true;
                            if !stage.reactivate(
                                activation.io_channel_id(),
                                activation.user_channel_id(),
                                share_id,
                                enable_server_pointer,
                                pointer_software_rendering,
                                static_channel_chunk_size,
                            ) {
                                return Err(error(
                                    "The RDP server negotiated an invalid static channel chunk size.",
                                ));
                            }
                            break;
                        }
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Err(error("RDP session reactivation timed out."));
                        }
                        framed.get_inner().0.sock.set_read_timeout(remaining)?;
                        output.clear();
                        let written = if let Some(hint) = activation.next_pdu_hint() {
                            let pdu = framed.read_by_hint(hint)?;
                            activation.step(&pdu, framed.last_read_at(), &mut output)
                        } else {
                            activation.step_no_input(&mut output)
                        }
                        .map_err(|_| error("RDP session reactivation failed."))?;
                        if let Some(length) = written.size() {
                            framed.write_all(&output[..length])?;
                        }
                    }
                    framed
                        .get_inner()
                        .0
                        .sock
                        .set_read_timeout(INPUT_POLL_INTERVAL)?;
                    ctx.request_repaint();
                }
                _ => {}
            }
        }
        // Bundle damage from PDUs already buffered, without waiting for the network
        // or delaying updates through a burst beyond the presentation budget.
        if !dirty_regions.is_empty() {
            let started = damage_batch_started.get_or_insert_with(Instant::now);
            if started.elapsed() < Duration::from_millis(4)
                && ironrdp::pdu::find_size(framed.peek())
                    .is_ok_and(|next| next.is_some_and(|pdu| pdu.length <= framed.peek().len()))
            {
                continue;
            }
        }
        damage_batch_started = None;
        let has_new_frame = !dirty_regions.is_empty();
        publish_damage(
            &mut dirty_regions,
            &image,
            width,
            height,
            state,
            ctx,
            &mut converted_damage,
            &mut merged_damage,
        )?;
        if waiting_for_resized_frame && has_new_frame {
            waiting_for_resized_frame = false;
            state.lock().unwrap().rdp_resize_started = None;
            ctx.request_repaint();
        }
    }
}

enum ConnectionLogin<'a> {
    Legacy { path: &'a Path, password: Option<Zeroizing<String>> },
    #[cfg(target_os = "linux")]
    Protected { authority: &'a Arc<super::session::protected_direct::Client>, password: Option<&'a Zeroizing<String>> },
}

fn direct_transport(hostname: &str, port: u16) -> io::Result<(Box<dyn DesktopStream>, SocketAddr)> {
    #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
    if launch_fixture::active() {
        return launch_fixture::dial(hostname, port);
    }
    let socket = open_direct(hostname, port)?;
    let local_addr = socket.local_addr()?;
    Ok((Box::new(socket), local_addr))
}

impl<'a> ConnectionLogin<'a> {
    fn claim_attempt(&self) -> io::Result<Option<std::sync::MutexGuard<'a, ()>>> {
        match self {
            Self::Legacy { .. } => Ok(None),
            #[cfg(target_os = "linux")]
            Self::Protected { authority, .. } => {
                let client: &'a Arc<super::session::protected_direct::Client> = *authority;
                client.claim_attempt().map(Some)
            }
        }
    }
    fn legacy_path(&self) -> Option<&'a Path> {
        match self {
            Self::Legacy { path, .. } => Some(*path),
            #[cfg(target_os = "linux")]
            Self::Protected { .. } => None,
        }
    }

    fn legacy_password(&mut self, host: &SshRemoteHost) -> io::Result<Option<Zeroizing<String>>> {
        match self {
            Self::Legacy { password, .. } => match password.take() {
                Some(password) => Ok(Some(password)),
                None => credentials::load(host, DesktopProtocol::Rdp)
                    .map_err(|message| authentication_error(&message))?
                    .map(Some)
                    .ok_or_else(|| authentication_error("No saved RDP password is available for this host.")),
            },
            #[cfg(target_os = "linux")]
            Self::Protected { .. } => Ok(None),
        }
    }

    fn pin_for_negotiation(&self, _host: &SshRemoteHost) -> io::Result<Option<String>> {
        match self {
            Self::Legacy { .. } => Ok(None),
            #[cfg(target_os = "linux")]
            Self::Protected { authority, password } => {
                super::session::protected_direct::route_scope(_host, DesktopProtocol::Rdp, authority.target())?;
                let has_login = password.is_some() || authority.has_login()?;
                let pin = authority.pin()?;
                if pin.is_some() && !has_login {
                    return Err(authentication_error("Enter a password for this protected RDP session. It will not be saved."));
                }
                Ok(pin)
            }
        }
    }

    fn release_after_tls(&self, _config: &mut connector::Config, _host: &SshRemoteHost, _profile: &RdpProfile, _pin: Option<&str>) -> io::Result<()> {
        match self {
            Self::Legacy { .. } => Ok(()),
            #[cfg(target_os = "linux")]
            Self::Protected { authority, password } => {
                if Some(authority.exact_pin()?.as_str()) != _pin {
                    return Err(error("The protected RDP certificate pin changed before sign-in."));
                }
                if let Some(password) = password {
                    set_connector_login(_config, _host, _profile, password);
                } else {
                    let password = authority.login_password(_pin.ok_or_else(|| error("Missing protected RDP pin."))?)?
                        .ok_or_else(|| authentication_error("Enter a password for this protected RDP session. It will not be saved."))?;
                    set_connector_login(_config, _host, _profile, &password);
                }
                Ok(())
            }
        }
    }
}

#[derive(Default)]
struct ConnectReview {
    requested: AtomicBool,
    approved: std::sync::OnceLock<String>,
}

#[cfg(target_os = "linux")]
struct VaultPins {
    authority: Arc<super::session::protected_direct::Client>,
    previous: Option<String>,
    result: Arc<ConnectReview>,
    ticket: Mutex<Option<(super::session::protected_direct::Approval, String)>>,
}

#[cfg(target_os = "linux")]
impl super::trust::PinStore for VaultPins {
    fn lookup(&self) -> io::Result<Option<String>> { Ok(self.previous.clone()) }

    fn stage_review(&self, fingerprint: &str) -> io::Result<()> {
        self.result.requested.store(true, Ordering::Release);
        let mut ticket = self.ticket.lock().unwrap();
        if ticket.is_some() { return Err(error("The protected certificate review is already pending.")); }
        let token = if let Some(previous) = &self.previous {
            self.authority.stage_replacement(previous, fingerprint)?
        } else {
            self.authority.stage(fingerprint)?
        };
        *ticket = Some((token, fingerprint.to_owned()));
        Ok(())
    }

    fn cancel_review(&self) {
        if let Some((ticket, _)) = self.ticket.lock().unwrap().take() {
            let _ = self.authority.answer(ticket, false);
        }
    }

    fn persist(&self, fingerprint: &str) -> io::Result<()> {
        let (ticket, staged) = self.ticket.lock().unwrap().take().ok_or_else(|| error("The protected certificate review has expired."))?;
        if fingerprint != staged {
            let _ = self.authority.answer(ticket, false);
            return Err(error("The protected certificate no longer matches its review."));
        }
        self.authority.answer(ticket, true)?;
        self.result.approved.set(staged).map_err(|_| error("The protected RDP certificate approval was reused."))
    }
}

#[cfg(all(test, target_os = "linux"))]
struct ExactPin(String);

#[cfg(all(test, target_os = "linux"))]
impl super::trust::PinStore for ExactPin {
    fn lookup(&self) -> io::Result<Option<String>> { Ok(Some(self.0.clone())) }
    fn persist(&self, _: &str) -> io::Result<()> { Err(error("The protected pin must be enrolled by the launcher.")) }
}

include!("rdp/gateway.rs");

include!("rdp/graphics.rs");

include!("rdp/display_config.rs");

include!("rdp/tests.rs");
