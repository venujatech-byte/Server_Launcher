pub(crate) fn display_dimensions(width: u32, height: u32) -> [u32; 2] {
    [width.clamp(200, 4096) & !1, height.clamp(200, 4096)]
}

fn fit_server_limit(width: u32, height: u32, area: u64) -> Option<[u32; 2]> {
    if area < 40_000 {
        return None;
    }
    if u64::from(width) * u64::from(height) <= area {
        return Some([width, height]);
    }
    let scale = (area as f64 / (f64::from(width) * f64::from(height))).sqrt();
    let [width, height] = display_dimensions(
        (f64::from(width) * scale) as u32,
        (f64::from(height) * scale) as u32,
    );
    let height = height.min((area / u64::from(width)) as u32);
    if height < 200 {
        Some([width.min((area / 200) as u32 & !1), 200])
    } else {
        Some([width, height])
    }
}

fn open_direct(hostname: &str, port: u16) -> io::Result<TcpStream> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let addresses = (hostname, port)
        .to_socket_addrs()
        .map_err(|_| error("Could not resolve the RDP host."))?;
    let socket = super::tunnel::connect_direct(addresses, deadline, Duration::from_secs(3))
        .map_err(|_| error("Could not connect to the RDP port. Check that Remote Desktop is enabled on the host."))?;
    super::tunnel::configure_direct_socket(&socket)?;
    socket.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    socket.set_write_timeout(Some(CONNECT_TIMEOUT))?;
    Ok(socket)
}

fn initial_dimensions(
    profile: &RdpProfile,
    monitor_size: Option<[u32; 2]>,
    fit_window_size: Option<[u32; 2]>,
) -> [u16; 2] {
    if let Some(size) = fit_window_size {
        return size.map(|side| side.clamp(1, 4096) as u16);
    }
    match profile.resolution {
        Resolution::Fixed => [profile.width.clamp(1, 4096), profile.height.clamp(1, 4096)],
        Resolution::MatchLocalScreen => monitor_size.unwrap_or([1280, 720]).map(|size| size as u16),
        Resolution::FitWindow => fit_window_size
            .unwrap_or([1280, 720])
            .map(|size| size.clamp(200, 4096) as u16),
    }
}

fn dual_monitor_layout(
    width: u32,
    height: u32,
    max_monitor_area: u64,
) -> Option<DisplayControlMonitorLayout> {
    let monitor_width = (width.min(8192) / 2) & !1;
    if monitor_width < 200 || !(200..=8192).contains(&height) {
        return None;
    }
    let layout_area = u64::from(monitor_width) * u64::from(height) * 2;
    if layout_area > max_monitor_area {
        return None;
    }
    let primary = MonitorLayoutEntry::new_primary(monitor_width, height).ok()?;
    let secondary = MonitorLayoutEntry::new_secondary(monitor_width, height)
        .ok()?
        .with_position(monitor_width as i32, 0)
        .ok()?;
    DisplayControlMonitorLayout::new(&[primary, secondary]).ok()
}

#[cfg(test)]
#[test]
fn multi_monitor_layout_fits_area_and_places_two_outputs_side_by_side() {
    let layout = dual_monitor_layout(1920, 1080, 1920 * 1080).unwrap();
    assert_eq!(layout.monitors().len(), 2);
    assert!(layout.monitors()[0].is_primary());
    assert_eq!(layout.monitors()[0].position(), Some((0, 0)));
    assert_eq!(layout.monitors()[0].dimensions(), (960, 1080));
    assert_eq!(layout.monitors()[1].position(), Some((960, 0)));
    assert!(dual_monitor_layout(1920, 1080, 100).is_none());
}

fn config(
    host: &SshRemoteHost,
    profile: &RdpProfile,
    password: &str,
    monitor_size: Option<[u32; 2]>,
    fit_window_size: Option<[u32; 2]>,
) -> connector::Config {
    let mut result = config_before_login(profile, monitor_size, fit_window_size);
    set_connector_login(&mut result, host, profile, password);
    result
}

fn set_connector_login(
    config: &mut connector::Config,
    host: &SshRemoteHost,
    profile: &RdpProfile,
    password: &str,
) {
    let username = if profile.same_username_as_ssh {
        &host.user
    } else {
        &profile.username
    };
    config.credentials = connector::Credentials::UsernamePassword {
        username: username.clone(),
        password: password.to_owned(),
    };
    config.domain = (!profile.domain.trim().is_empty()).then(|| profile.domain.clone());
}

fn config_before_login(
    profile: &RdpProfile,
    monitor_size: Option<[u32; 2]>,
    fit_window_size: Option<[u32; 2]>,
) -> connector::Config {
    let (enable_tls, enable_credssp) = match profile.security {
        RdpSecurity::Auto => (true, true),
        RdpSecurity::Nla => (false, true),
        RdpSecurity::Tls => (true, false),
    };
    let [width, height] = initial_dimensions(profile, monitor_size, fit_window_size);
    let (color_depth, lossy_compression) = bitmap_quality(profile);
    let mut performance = PerformanceFlags::default();
    performance.set(PerformanceFlags::DISABLE_WALLPAPER, !profile.wallpaper);
    performance.set(
        PerformanceFlags::ENABLE_FONT_SMOOTHING,
        profile.font_smoothing,
    );
    performance.set(
        PerformanceFlags::DISABLE_MENUANIMATIONS,
        !profile.animations,
    );
    performance.set(PerformanceFlags::DISABLE_THEMING, !profile.themes);
    connector::Config {
        credentials: connector::Credentials::UsernamePassword {
            // With no account, IronRDP also omits the cleartext mstshash
            // cookie that would otherwise contain the configured username.
            username: String::new(),
            password: String::new(),
        },
        domain: None,
        enable_tls,
        enable_credssp,
        enable_standard_rdp_security: false,
        keyboard_type: KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_layout: profile.keyboard_layout.unwrap_or(0),
        keyboard_functional_keys_count: 12,
        connection_type: ironrdp::pdu::gcc::ConnectionType::BroadbandHigh,
        ime_file_name: String::new(),
        dig_product_id: String::new(),
        desktop_size: connector::DesktopSize { width, height },
        bitmap: ironrdp::pdu::rdp::capability_sets::client_codecs_capabilities(&[])
            .ok()
            .map(|codecs| connector::BitmapConfig {
                color_depth,
                lossy_compression,
                codecs,
            }),
        client_build: 0,
        client_name: "ServerLauncher".into(),
        client_dir: String::new(),
        platform: if cfg!(windows) {
            MajorPlatformType::WINDOWS
        } else {
            MajorPlatformType::UNIX
        },
        enable_server_pointer: false,
        request_data: None,
        autologon: true,
        enable_audio_playback: profile.audio == Audio::Local,
        enable_audio_capture: profile.mic,
        audio_playback_mode: (profile.audio == Audio::Ssh)
            .then_some(connector::AudioPlaybackMode::Server),
        compression_type: Some(CompressionType::Rdp61),
        pointer_software_rendering: false,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: color_depth != 8,
        rdp_version: ironrdp::pdu::gcc::RdpVersion::V5_PLUS,
        performance_flags: performance,
        desktop_scale_factor: 0,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_layout: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        hardware_id: None,
        license_cache: None,
        timezone_info: TimezoneInfo::default(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: ironrdp::pdu::rdp::capability_sets::RailSupportLevel::empty(),
    }
}

fn bitmap_quality(profile: &RdpProfile) -> (u32, bool) {
    if let Some(color_profile) = profile.color_profile {
        return match color_profile {
            RdpColorProfile::Automatic
            | RdpColorProfile::GfxRfx
            | RdpColorProfile::GfxRfxProgressive
            | RdpColorProfile::GfxAvc420
            | RdpColorProfile::GfxAvc444
            | RdpColorProfile::RemoteFx
            | RdpColorProfile::TrueColor32 => (32, false),
            RdpColorProfile::TrueColor24 => (24, false),
            RdpColorProfile::HighColor16 => (16, false),
            RdpColorProfile::HighColor15 => (15, false),
            RdpColorProfile::Color256 => (8, false),
        };
    }
    match profile.quality {
        Quality::Auto => (
            match profile.color_depth {
                16 | 24 => u32::from(profile.color_depth),
                _ => 32,
            },
            false,
        ),
        Quality::Best => (32, false),
        Quality::Good => (24, true),
        Quality::Fast => (16, true),
    }
}

fn administrative_cluster_data(enabled: bool) -> Option<ironrdp::pdu::gcc::ClientClusterData> {
    use ironrdp::pdu::gcc::{ClientClusterData, RedirectionFlags, RedirectionVersion};

    enabled.then_some(ClientClusterData {
        flags: RedirectionFlags::REDIRECTION_SUPPORTED
            | RedirectionFlags::REDIRECTED_SESSION_FIELD_VALID,
        redirection_version: RedirectionVersion::V5,
        redirected_session_id: 0,
    })
}

#[cfg(test)]
#[test]
fn rdp_quality_presets_set_bitmap_depth_and_adaptive_color() {
    let mut profile = RdpProfile::default();
    assert_eq!(bitmap_quality(&profile), (32, false));
    profile.color_depth = 16;
    assert_eq!(bitmap_quality(&profile), (16, false));
    profile.quality = Quality::Best;
    assert_eq!(bitmap_quality(&profile), (32, false));
    profile.quality = Quality::Good;
    assert_eq!(bitmap_quality(&profile), (24, true));
    profile.quality = Quality::Fast;
    assert_eq!(bitmap_quality(&profile), (16, true));
    profile.color_profile = Some(RdpColorProfile::HighColor15);
    assert_eq!(bitmap_quality(&profile), (15, false));
    profile.color_profile = Some(RdpColorProfile::TrueColor24);
    assert_eq!(bitmap_quality(&profile), (24, false));
    profile.color_profile = Some(RdpColorProfile::Color256);
    assert_eq!(bitmap_quality(&profile), (8, false));
}
