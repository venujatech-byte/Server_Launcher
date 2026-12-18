//! The launcher owns this private pipe. The first frame is separate from focus bytes.
use crate::{
    config::{ConfigFile, RemoteDesktopSettings, SshRemoteHost},
    remote_desktop::credentials::DesktopProtocol,
};
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 4] = b"SLD1";
const LIMIT: usize = 64 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    protocol: String,
    host: SshRemoteHost,
    settings: RemoteDesktopSettings,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid remote desktop startup data.")
}

pub(super) fn encode(
    host: &SshRemoteHost,
    protocol: DesktopProtocol,
    settings: &RemoteDesktopSettings,
) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut host = host.clone();
    host.password.zeroize();
    match protocol {
        DesktopProtocol::Rdp => host.vnc = None,
        DesktopProtocol::Vnc => host.rdp = None,
    }
    let settings = RemoteDesktopSettings { extra: Default::default(), ..settings.clone() };
    let snapshot = Snapshot { protocol: protocol.label().into(), host, settings };
    let mut frame = Zeroizing::new(MAGIC.to_vec());
    frame.extend([0; 4]);
    serde_json::to_writer(&mut *frame, &snapshot).map_err(|_| invalid())?;
    let length = frame.len() - 8;
    if length > LIMIT {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Remote desktop startup data exceeds 64 KiB."));
    }
    frame[4..8].copy_from_slice(&(length as u32).to_be_bytes());
    Ok(frame)
}

pub(crate) fn read(
    input: &mut impl Read,
    id: &str,
    protocol: DesktopProtocol,
) -> io::Result<(SshRemoteHost, RemoteDesktopSettings)> {
    let mut prefix = [0; 8];
    input.read_exact(&mut prefix).map_err(|_| invalid())?;
    let len = u32::from_be_bytes(prefix[4..].try_into().map_err(|_| invalid())?) as usize;
    if &prefix[..4] != MAGIC || !(1..=LIMIT).contains(&len) {
        return Err(invalid());
    }
    let mut data = Zeroizing::new(vec![0; len]);
    input.read_exact(&mut data).map_err(|_| invalid())?;
    let Snapshot { protocol: selected, mut host, settings } = serde_json::from_slice(&data).map_err(|_| invalid())?;
    let password_present = !host.password.is_empty();
    host.password.zeroize();
    let scoped = match protocol {
        DesktopProtocol::Rdp => host.vnc.is_none() && host.rdp.as_ref().is_some_and(|p| p.enabled),
        DesktopProtocol::Vnc => host.rdp.is_none() && host.vnc.as_ref().is_some_and(|p| p.enabled),
    };
    if password_present || selected != protocol.label() || host.id != id || !scoped || settings.extra != Default::default() {
        return Err(invalid());
    }
    Ok((host, settings))
}

/// Keep the inherited and standalone profile sources mutually exclusive.
pub(crate) fn select_startup(
    id: &str,
    inherited: bool,
    framed: impl FnOnce() -> io::Result<(SshRemoteHost, RemoteDesktopSettings)>,
    legacy: impl FnOnce() -> ConfigFile,
) -> io::Result<(Option<SshRemoteHost>, RemoteDesktopSettings)> {
    if inherited {
        let (host, settings) = framed()?;
        Ok((Some(host), settings))
    } else {
        let config = legacy();
        Ok((
            config.ssh_hosts.into_iter().find(|host| host.id == id),
            config.remote_desktop,
        ))
    }
}

/// The Linux subset that needs no inherited saved password or provider
/// reference. Encoding a frame does not authenticate an arbitrary stdin
/// sender, authorize a child launch, or authorize a settings pathname.
#[cfg(target_os = "linux")]
pub(crate) fn encode_protected_credential_free(
    host: &SshRemoteHost,
    protocol: DesktopProtocol,
    settings: &RemoteDesktopSettings,
) -> io::Result<Zeroizing<Vec<u8>>> {
    let no_identity = host.key_path.trim().is_empty() && !host.use_agent;
    let unavailable = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "The protected desktop needs authentication or transport unavailable to this child.",
        )
    };
    if !host.password.is_empty() || host.credential_ref.is_some() {
        return Err(unavailable());
    }
    match protocol {
        DesktopProtocol::Rdp => {
            let profile = host.rdp.as_ref().filter(|p| p.enabled).ok_or_else(unavailable)?;
            if profile.credential_ref.is_some()
                || (profile.tunnel_via_ssh && (no_identity || !profile.gateway.trim().is_empty()))
            {
                return Err(unavailable());
            }
        }
        DesktopProtocol::Vnc => {
            let profile = host.vnc.as_ref().filter(|p| p.enabled).ok_or_else(unavailable)?;
            if profile.credential_ref.is_some()
                || (!profile.username.trim().is_empty() && !profile.tunnel_via_ssh)
                || ((profile.tunnel_via_ssh || profile.playback_over_ssh) && no_identity)
            {
                return Err(unavailable());
            }
        }
    }
    encode(host, protocol, settings)
}

/// The authenticated owner retains all OS credential references. Children
/// receive only the selected profile; credentials come from the owner channel.
#[cfg(target_os = "linux")]
pub(crate) fn encode_protected_owner(
    host: &SshRemoteHost,
    protocol: DesktopProtocol,
    settings: &RemoteDesktopSettings,
) -> io::Result<Zeroizing<Vec<u8>>> {
    if !host.password.is_empty() {
        return Err(invalid());
    }
    let mut selected = host.clone();
    selected.credential_ref = None;
    if let Some(profile) = &mut selected.rdp { profile.credential_ref = None; }
    if let Some(profile) = &mut selected.vnc { profile.credential_ref = None; }
    encode(&selected, protocol, settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (SshRemoteHost, RemoteDesktopSettings) {
        let host = serde_json::from_str(r#"{"id":"target","name":"known","host":"example.invalid","password":"excluded-fixture-secret","rdp":{"enabled":true,"credential_ref":"selected-os-reference"},"vnc":{"enabled":true,"credential_ref":"different-credential"}}"#).unwrap();
        let settings = serde_json::from_str(r#"{"clipboard_image_limit_mb":42,"h264_library_path":"example-library","unknown":"excluded-opaque-value"}"#).unwrap();
        (host, settings)
    }

    #[test]
    fn scoped_frame_leaves_focus_bytes_and_excludes_unrelated_data() {
        let (host, settings) = fixture();
        let mut frame = encode(&host, DesktopProtocol::Rdp, &settings).unwrap();
        let payload = std::str::from_utf8(&frame[8..]).unwrap();
        for excluded in ["excluded-fixture-secret", "different-credential", "excluded-opaque-value"] {
            assert!(!payload.contains(excluded));
        }
        frame.extend(b"ff");
        let mut input = &frame[..];
        let (selected, options) = read(&mut input, "target", DesktopProtocol::Rdp).unwrap();
        assert_eq!(input, b"ff");
        assert_eq!(selected.rdp.unwrap().credential_ref.as_deref(), Some("selected-os-reference"));
        assert!(selected.vnc.is_none());
        assert_eq!(options.clipboard_image_limit_mb, 42);
        assert_eq!(options.h264_library_path.as_deref(), Some(std::path::Path::new("example-library")));
    }

    #[test]
    fn rejects_invalid_framing_or_binding_without_an_ambient_fallback() {
        let (mut host, settings) = fixture();
        let mut frame = encode(&host, DesktopProtocol::Vnc, &settings).unwrap();
        assert!(read(&mut &frame[..], "other", DesktopProtocol::Vnc).is_err());
        assert!(read(&mut &frame[..], "target", DesktopProtocol::Rdp).is_err());
        assert!(read(&mut &frame[..frame.len() - 1], "target", DesktopProtocol::Vnc).is_err());
        frame[..4].copy_from_slice(b"SLD0");
        assert!(read(&mut &frame[..], "target", DesktopProtocol::Vnc).is_err());
        frame[..4].copy_from_slice(MAGIC);
        frame[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(read(&mut &frame[..], "target", DesktopProtocol::Vnc).is_err());
        host.key_path = "a".repeat(LIMIT);
        assert!(encode(&host, DesktopProtocol::Vnc, &settings).is_err());
    }
}
