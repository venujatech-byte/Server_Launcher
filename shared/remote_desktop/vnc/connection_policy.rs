fn reconnect_delay(attempt: u32, entropy: u64) -> Duration {
    let base_ms = 1_000_u64 << attempt;
    Duration::from_millis(base_ms + entropy % (base_ms / 4 + 1))
}

fn should_retry(auto_reconnect: bool, retries: u32) -> bool {
    auto_reconnect && retries < 5
}

fn should_retry_after(
    auto_reconnect: bool,
    retries: u32,
    error_kind: Option<io::ErrorKind>,
) -> bool {
    should_retry(auto_reconnect, retries) && error_kind != Some(io::ErrorKind::PermissionDenied)
}

fn use_rgb565(quality: Quality, color_depth: u8) -> bool {
    match quality {
        Quality::Fast => true,
        Quality::Auto => color_depth <= 16,
        Quality::Best | Quality::Good => false,
    }
}

fn tight_quality_encodings(quality: Quality, tight_enabled: bool) -> Vec<i32> {
    if !tight_enabled {
        return Vec::new();
    }
    let (compression, jpeg_quality) = match quality {
        Quality::Auto => return Vec::new(),
        Quality::Fast => (1, 3),
        Quality::Good => (5, 6),
        Quality::Best => (9, 9),
    };
    vec![
        COMPRESS_LEVEL_0 + compression,
        QUALITY_LEVEL_0 + jpeg_quality,
    ]
}

#[cfg(test)]
mod warning_tests {
    use super::needs_unencrypted_warning;

    #[test]
    fn warns_for_public_and_unresolved_vnc_hosts() {
        assert!(needs_unencrypted_warning("203.0.113.10"));
        assert!(needs_unencrypted_warning("vnc.example.test"));
        assert!(!needs_unencrypted_warning("192.168.1.12"));
        assert!(!needs_unencrypted_warning("100.94.20.30"));
    }
}

fn error(message: &str) -> io::Error {
    io::Error::other(message)
}

fn authentication_error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        }
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or_else(
            || ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
            |ip| private(IpAddr::V4(ip)),
        ),
    }
}

pub(crate) fn needs_unencrypted_warning(host: &str) -> bool {
    let address = host.trim().trim_matches(['[', ']']);
    // shortcut: hostnames are treated as potentially public; resolve asynchronously to avoid a
    // conservative warning for private DNS names.
    address
        .parse::<IpAddr>()
        .map_or(true, |address| !private(address))
}
