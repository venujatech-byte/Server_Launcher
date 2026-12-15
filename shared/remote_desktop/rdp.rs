//! The blocking IronRDP client runs inside the isolated viewer process.

use super::{
    credentials::{self, DesktopProtocol},
    framebuffer::Region,
    profile::{Audio, Clipboard, Quality, RdpColorProfile, RdpProfile, RdpSecurity, Resolution},
    trust::Verifier,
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
use x509_cert::der::Decode;
use zeroize::Zeroizing;

include!("rdp/audio.rs");

#[derive(Clone)]
pub(crate) struct RuntimeOptions {
    pub clipboard_image_limit_bytes: usize,
    pub image_send_gate: Arc<super::clipboard_image::ImageSendGate>,
    pub h264_library_path: Option<PathBuf>,
}

fn run(
    host: &SshRemoteHost,
    config_path: &Path,
    options: &RuntimeOptions,
    monitor_size: Option<[u32; 2]>,
    fit_window_size: Option<[u32; 2]>,
    session_password: Option<Zeroizing<String>>,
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
    let password = match session_password {
        Some(password) => password,
        None => credentials::load(host, DesktopProtocol::Rdp)
            .map_err(|message| authentication_error(&message))?
            .ok_or_else(|| {
                authentication_error("No saved RDP password is available for this host.")
            })?,
    };
    let hostname = host.host.trim().trim_matches(['[', ']']);
    let server_name = rustls::pki_types::ServerName::try_from(hostname.to_owned())
        .map_err(|_| error("The saved RDP host is not a valid TLS name."))?;

    let (socket, local_addr): (Box<dyn DesktopStream>, SocketAddr) =
        if !profile.gateway.trim().is_empty() {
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
                &password,
            )?
        } else if profile.tunnel_via_ssh {
            let target = super::probe::tunnel_target_for_session(
                host,
                DesktopProtocol::Rdp,
                profile.port,
            );
            (
                tunnel::open(
                    host,
                    target,
                    profile.port,
                    CONNECT_TIMEOUT,
                    Some(config_path),
                )?,
                SocketAddr::from(([127, 0, 0, 1], 0)),
            )
        } else {
            let socket = open_direct(hostname, profile.port)?;
            let local_addr = socket.local_addr()?;
            (Box::new(socket), local_addr)
        };
    let sent_bytes = state.lock().unwrap().sent_bytes.clone();
    let socket = tunnel::count_writes(socket, sent_bytes);
    let mut framed = Framed::new(socket);
    let mut connector =
        connector::ClientConnector::new(
            config(host, profile, &password, monitor_size, fit_window_size),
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
    let upgrade = ironrdp_blocking::connect_begin(&mut framed, &mut connector).map_err(|_| {
        error("RDP security negotiation failed. Check the server's NLA and TLS settings.")
    })?;
    let (socket, unprocessed) = framed.into_inner();
    if !unprocessed.is_empty() {
        return Err(error(
            "The RDP server sent unexpected data before the TLS handshake.",
        ));
    }

    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(Verifier::new(
        config_path,
        host,
        provider.clone(),
        state.clone(),
        ctx.clone(),
    ));
    let mut tls_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| error("Could not configure RDP TLS."))?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    tls_config.resumption = rustls::client::Resumption::disabled();

    let tls_client = rustls::ClientConnection::new(Arc::new(tls_config), server_name)
        .map_err(|_| error("Could not start RDP TLS."))?;
    let mut tls_stream = rustls::StreamOwned::new(tls_client, socket);
    while tls_stream.conn.is_handshaking() {
        tls_stream
            .conn
            .complete_io(&mut tls_stream.sock)
            .map_err(|_| error(verifier.failure()))?;
    }
    verifier.finish()?;
    let cert = tls_stream
        .conn
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or_else(|| error("The RDP host did not send a certificate."))?;
    let cert = x509_cert::Certificate::from_der(cert.as_ref())
        .map_err(|_| error("The RDP host sent an invalid certificate."))?;
    let binding = cert
        .tbs_certificate
        .subject_public_key_info
        .subject_public_key
        .as_bytes()
        .ok_or_else(|| error("The RDP server key could not be read."))?
        .to_owned();
    let upgrade = ironrdp_blocking::mark_as_upgraded(upgrade, &mut connector);
    let mut framed = Framed::new(tls_stream);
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
            super::ssh_audio::start(host, state, ctx.clone())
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
            } else if let Input::ClipboardImage(image, epoch) = &event {
                #[cfg(debug_assertions)]
                trace(format_args!("local image received channel_ready={clipboard_ready:?} direction={:?}", profile.clipboard));
                if matches!(
                    profile.clipboard,
                    Clipboard::Both | Clipboard::LocalToRemote
                ) {
                    if let Some(channel) = stage.get_svc_processor_mut::<CliprdrClient>() {
                        if let Some(clipboard) = channel.downcast_backend_mut::<super::rdp_clipboard::ClipboardBackend>() {
                            if !clipboard.offer_local_image(image.clone(), *epoch) {
                                continue;
                            }
                            if let Ok(offer) = channel.initiate_copy(&[
                                super::rdp_clipboard::png_format(),
                                ClipboardFormat::new(ClipboardFormatId::CF_DIB),
                                ClipboardFormat::new(ClipboardFormatId::CF_DIBV5),
                            ]) {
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

include!("rdp/gateway.rs");

include!("rdp/graphics.rs");

include!("rdp/display_config.rs");

include!("rdp/tests.rs");
