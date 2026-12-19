//! Exact transport and endpoint scope for the private protected RDP fixture.
use crate::{config::SshRemoteHost, remote_desktop::rdp::gateway_endpoint, ssh_credentials};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;

const REFUSED: &str = "The owned RDP trust review is no longer valid.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Direct,
    // The established connection's actual remote forward destination,
    // including a detected listener or loopback fallback.
    Ssh(SocketAddr),
    Gateway,
}

pub(crate) fn endpoint(host: &SshRemoteHost, route: Route) -> Result<String, String> {
    let profile = host.rdp.as_ref().filter(|p| p.enabled).ok_or(REFUSED)?;
    let name = host.host.trim().trim_matches(['[', ']']);
    if host.id.is_empty() || name.is_empty() || profile.port == 0 {
        return Err(REFUSED.into());
    }
    let gateway = !profile.gateway.trim().is_empty();
    let (transport, ssh, target) = match route {
        Route::Direct if !gateway && !profile.tunnel_via_ssh => {
            ("direct", String::new(), String::new())
        }
        Route::Ssh(target)
            if !gateway && profile.tunnel_via_ssh && target.port() == profile.port =>
        {
            ("ssh", ssh_credentials::binding(host), target.to_string())
        }
        Route::Gateway if gateway && !profile.tunnel_via_ssh => (
            "gateway",
            String::new(),
            gateway_endpoint(&profile.gateway).map_err(|_| REFUSED)?,
        ),
        _ => return Err(REFUSED.into()),
    };
    let mut hash = Sha256::new();
    for token in [
        "server-launcher/protected-rdp-endpoint/v1",
        host.id.as_str(),
        name,
        transport,
        &ssh,
        &target,
    ] {
        hash.update((token.len() as u64).to_le_bytes());
        hash.update(token.as_bytes());
    }
    hash.update(profile.port.to_le_bytes());
    Ok(format!("{:x}", hash.finalize()))
}

/// Legacy SSH pins authenticated the certificate for a saved SSH profile
/// without recording the forwarded listener. Preserve that pin separately
/// from exact-target pins so a changed target never bypasses the old pin.
pub(crate) fn legacy_tunnel(host: &SshRemoteHost) -> Option<String> {
    let profile = host.rdp.as_ref().filter(|p| p.enabled && p.tunnel_via_ssh && p.gateway.trim().is_empty() && p.port != 0)?;
    let mut hash = Sha256::new();
    hash.update(b"server-launcher/protected-rdp-legacy-tunnel/v1");
    hash.update(ssh_credentials::binding(host).as_bytes());
    hash.update(profile.port.to_le_bytes());
    Some(format!("{:x}", hash.finalize()))
}
