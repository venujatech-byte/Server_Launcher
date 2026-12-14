pub(super) fn remote_file_uri_paths(text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let Some(uri) = line.strip_prefix("file://") else {
            continue;
        };
        let path = if uri.starts_with('/') {
            uri.to_owned()
        } else if let Some((authority, path)) = uri.split_once('/') {
            if !authority.eq_ignore_ascii_case("localhost") {
                continue;
            }
            format!("/{path}")
        } else {
            continue;
        };
        let Some(path) = percent_decode_uri_path(&path) else {
            continue;
        };
        if !path.starts_with('/') || path.split('/').any(|component| component == "..")
            || path.contains(['\0', '\r', '\n'])
        {
            continue;
        }
        if !paths.contains(&path) {
            paths.push(path);
            if paths.len() == 128 {
                break;
            }
        }
    }
    paths
}

fn percent_decode_uri_path(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            decoded.push((hex_digit(high)? << 4) | hex_digit(low)?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn discard_clipboard(stream: &mut impl Read, mut remaining: u32) -> io::Result<()> {
    // Bound the work spent skipping an unwanted clipboard message from the server.
    if remaining > 16 * 1024 * 1024 {
        return Err(error(
            "The VNC server sent an excessively large clipboard message.",
        ));
    }
    let deadline = Instant::now() + TIMEOUT;
    let mut buffer = [0; 8192];
    while remaining != 0 {
        if Instant::now() >= deadline {
            return Err(error("Timed out skipping a VNC clipboard message."));
        }
        let length = (remaining as usize).min(buffer.len());
        let read = stream.read(&mut buffer[..length])?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        remaining -= read as u32;
    }
    Ok(())
}

struct CountReads<R> {
    stream: R,
    received_bytes: Arc<AtomicU64>,
}

impl<R: Read> Read for CountReads<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.stream.read(buffer)?;
        #[cfg(debug_assertions)]
        super::stats::bytes(length);
        self.received_bytes
            .fetch_add(length as u64, Ordering::Relaxed);
        Ok(length)
    }
}

fn open_direct(host: &SshRemoteHost, port: u16, user_timeout_secs: u32) -> io::Result<TcpStream> {
    let address = host.host.trim().trim_matches(['[', ']']);
    let addresses = (address, port)
        .to_socket_addrs()
        .map_err(|_| error("Could not resolve the VNC host."))?;
    let mut last_error = None;
    let stream = addresses
        .take(16)
        .find_map(|addr| match TcpStream::connect_timeout(&addr, TIMEOUT) {
            Ok(stream) => Some(stream),
            Err(error) => {
                last_error = Some(error);
                None
            }
        })
        .ok_or_else(|| {
            let hint = match last_error.as_ref().map(io::Error::kind) {
                Some(io::ErrorKind::ConnectionRefused) => {
                    "Check that VNC is listening on this port."
                }
                Some(io::ErrorKind::TimedOut) => "Check the network route and firewall.",
                _ => "Check that the host and VNC port are reachable.",
            };
            error(&format!("Could not reach VNC on TCP port {port}. {hint}"))
        })?;
    super::tunnel::configure_direct_socket(&stream)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    set_tcp_user_timeout(&stream, user_timeout_secs)?;
    Ok(stream)
}

fn set_tcp_user_timeout(stream: &TcpStream, seconds: u32) -> io::Result<()> {
    if seconds == 0 {
        return Ok(());
    }
    let timeout_ms = seconds.checked_mul(1_000).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "TCP user timeout is too large.",
        )
    })?;

    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;

        let result = unsafe {
            libc::setsockopt(
                stream.as_raw_fd(),
                libc::IPPROTO_TCP,
                libc::TCP_USER_TIMEOUT,
                (&timeout_ms as *const u32).cast(),
                std::mem::size_of_val(&timeout_ms) as libc::socklen_t,
            )
        };
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (stream, timeout_ms);
        Ok(())
    }
}

fn handshake(
    stream: &mut (impl Read + Write),
    shared: bool,
    username: Option<&[u8]>,
    password: Option<&[u8]>,
    allow_tunneled_plain: bool,
) -> io::Result<[usize; 2]> {
    authenticate(stream, username, password, allow_tunneled_plain)?;
    stream.write_all(&[u8::from(shared)])?;
    let mut init = [0; 24];
    stream.read_exact(&mut init)?;
    let name_length = u32::from_be_bytes(init[20..24].try_into().unwrap());
    if name_length > 4096 {
        return Err(error("The VNC desktop name exceeds the viewer limit."));
    }
    let mut name = [0; 4096];
    stream.read_exact(&mut name[..name_length as usize])?;
    Ok([
        usize::from(u16::from_be_bytes([init[0], init[1]])),
        usize::from(u16::from_be_bytes([init[2], init[3]])),
    ])
}

fn authenticate(
    stream: &mut (impl Read + Write + ?Sized),
    username: Option<&[u8]>,
    password: Option<&[u8]>,
    allow_tunneled_plain: bool,
) -> io::Result<()> {
    if username.is_some() && !allow_tunneled_plain {
        return Err(authentication_error(
            "VNC username authentication requires Tunnel via SSH so the credentials stay encrypted.",
        ));
    }
    if username.is_some() && password.map_or(true, |password| password.is_empty()) {
        return Err(authentication_error(
            "VNC username authentication requires a non-empty password.",
        ));
    }
    if password.is_some_and(|password| password.is_empty()) {
        return Err(authentication_error(
            "The saved VNC password is empty. Update it in the VNC tab.",
        ));
    }
    if username.is_none() && password.is_some_and(|password| password.len() > 8) {
        return Err(error(
            "Classic VNC passwords must be no longer than 8 bytes.",
        ));
    }
    if username.is_some_and(|username| username.is_empty() || username.len() > 1024)
        || password.is_some_and(|password| password.len() > 4096)
    {
        return Err(authentication_error(
            "VNC username/password authentication requires a non-empty username (at most 1024 bytes) and a password no longer than 4096 bytes.",
        ));
    }
    let mut version = [0; 12];
    stream.read_exact(&mut version)?;
    if !matches!(
        &version,
        b"RFB 003.003\n" | b"RFB 003.007\n" | b"RFB 003.008\n"
    ) {
        return Err(error("The server did not offer a supported VNC version."));
    }
    stream.write_all(&version)?;
    let preferred = if username.is_some() {
        19
    } else if password.is_some() {
        2
    } else {
        1
    };
    let compatible = if &version == b"RFB 003.003\n" {
        if username.is_some() {
            return Err(authentication_error(
                "This VNC server uses an older protocol without tunneled username authentication.",
            ));
        }
        let mut kind = [0; 4];
        stream.read_exact(&mut kind)?;
        let offered = u32::from_be_bytes(kind);
        if offered == u32::from(preferred) {
            true
        } else if offered == 2 && password.is_none() {
            return Err(authentication_error(
                "The VNC server requires a password. Enter one to connect.",
            ));
        } else {
            false
        }
    } else {
        let mut count = [0];
        stream.read_exact(&mut count)?;
        let mut offered = [0; 255];
        let offered = &mut offered[..usize::from(count[0])];
        stream.read_exact(offered)?;
        if offered.contains(&preferred) && (password.is_some() || !offered.contains(&2)) {
            stream.write_all(&[preferred])?;
            true
        } else if password.is_none() && offered.contains(&2) {
            return Err(authentication_error(
                "The VNC server requires a password. Enter one to connect.",
            ));
        } else {
            false
        }
    };
    if !compatible {
        return Err(error(
            "The VNC server did not offer a supported security mode.",
        ));
    }
    if username.is_some() {
        let mut server_version = [0; 2];
        stream.read_exact(&mut server_version)?;
        if server_version != [0, 2] {
            return Err(error(
                "The VNC server offered an unsupported VeNCrypt version.",
            ));
        }
        stream.write_all(&[0, 2])?;
        let mut acknowledgement = [0];
        stream.read_exact(&mut acknowledgement)?;
        if acknowledgement != [0] {
            return Err(authentication_error(
                "The VNC server rejected VeNCrypt negotiation.",
            ));
        }
        let mut count = [0];
        stream.read_exact(&mut count)?;
        if count[0] > 64 {
            return Err(error("The VNC server offered too many VeNCrypt subtypes."));
        }
        let mut subtypes = vec![0; usize::from(count[0]) * 4];
        stream.read_exact(&mut subtypes)?;
        if !subtypes
            .chunks_exact(4)
            .any(|subtype| subtype == 256u32.to_be_bytes())
        {
            return Err(authentication_error(
                "The VNC server does not offer VeNCrypt Plain authentication. Configure the server for VeNCrypt Plain and keep Tunnel via SSH enabled.",
            ));
        }
        stream.write_all(&256u32.to_be_bytes())?;
        let username = username.unwrap();
        let password = password
            .ok_or_else(|| authentication_error("Enter a VNC password before connecting."))?;
        stream.write_all(&(username.len() as u32).to_be_bytes())?;
        stream.write_all(&(password.len() as u32).to_be_bytes())?;
        stream.write_all(username)?;
        stream.write_all(password)?;
    } else if let Some(password) = password {
        let mut challenge = [0; 16];
        stream.read_exact(&mut challenge)?;
        let response = response(password, challenge);
        stream.write_all(&*response)?;
    }
    if username.is_some() || password.is_some() || &version == b"RFB 003.008\n" {
        let mut result = [0; 4];
        stream.read_exact(&mut result)?;
        if result != [0; 4] {
            return Err(authentication_error(
                "The VNC server rejected authentication. Check the password or try again later.",
            ));
        }
    }
    Ok(())
}

pub(crate) fn authenticate_session(
    host: &SshRemoteHost,
    config_path: Option<&Path>,
    port: u16,
    password: &Zeroizing<String>,
) -> Result<String, String> {
    if password.is_empty() {
        return Err("Enter the VNC password.".into());
    }
    let username = host
        .vnc
        .as_ref()
        .and_then(|profile| (!profile.username.trim().is_empty()).then_some(profile.username.as_str()));
    if username.is_none() && password.len() > 8 {
        return Err("Classic VNC passwords use at most 8 characters.".into());
    }
    let target = super::probe::tunnel_target_for_session(host, DesktopProtocol::Vnc, port);
    let mut stream = tunnel::open(host, target, port, TUNNEL_HANDSHAKE_TIMEOUT, config_path)
        .map_err(|error| format!("SSH tunnel: {error}"))?;
    stream
        .set_read_timeout(TIMEOUT)
        .map_err(|error| format!("SSH tunnel: {error}"))?;
    authenticate(
        &mut *stream,
        username.map(str::as_bytes),
        Some(password.as_bytes()),
        true,
    )
    .map_err(|error| match error.kind() {
        io::ErrorKind::PermissionDenied => error.to_string(),
        io::ErrorKind::ConnectionRefused
        | io::ErrorKind::UnexpectedEof
        | io::ErrorKind::BrokenPipe
        | io::ErrorKind::TimedOut => {
            "Session not running or connection refused through the SSH tunnel.".into()
        }
        _ => error.to_string(),
    })?;
    Ok("Authenticated".into())
}

fn response(password: &[u8], challenge: [u8; 16]) -> Zeroizing<[u8; 16]> {
    let mut key = Zeroizing::new([0; 8]);
    // Classic RFB uses at most eight password bytes with each byte’s bits reversed.
    for (target, byte) in key.iter_mut().zip(password) {
        *target = byte.reverse_bits();
    }
    let cipher = Des::new((&*key).into());
    let mut reply = Zeroizing::new(challenge);
    for chunk in reply.chunks_exact_mut(8) {
        cipher.encrypt_block(Block::<Des>::from_mut_slice(chunk));
    }
    reply
}

fn request(
    stream: &mut impl Write,
    [width, height]: [usize; 2],
    incremental: bool,
) -> io::Result<()> {
    let [w0, w1] = (width as u16).to_be_bytes();
    let [h0, h1] = (height as u16).to_be_bytes();
    stream.write_all(&[3, u8::from(incremental), 0, 0, 0, 0, w0, w1, h0, h1])
}

fn enable_continuous_updates(
    stream: &mut impl Write,
    [width, height]: [usize; 2],
) -> io::Result<()> {
    let [w0, w1] = (width as u16).to_be_bytes();
    let [h0, h1] = (height as u16).to_be_bytes();
    stream.write_all(&[CONTINUOUS_UPDATES_MESSAGE, 1, 0, 0, 0, 0, w0, w1, h0, h1])
}

fn fence_response(header: [u8; 8], payload: &[u8]) -> Option<([u8; 73], usize)> {
    let flags = u32::from_be_bytes(header[3..7].try_into().unwrap());
    if flags & FENCE_REQUEST == 0 {
        return None;
    }
    let mut reply = [0; 73];
    reply[0] = FENCE_MESSAGE;
    reply[4..8].copy_from_slice(&(flags & FENCE_BLOCK_FLAGS).to_be_bytes());
    reply[8] = payload.len() as u8;
    reply[9..9 + payload.len()].copy_from_slice(payload);
    Some((reply, 9 + payload.len()))
}
