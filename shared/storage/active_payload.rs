//! Private authority is inside the authenticated ciphertext, outside portable
//! settings. Ordinary settings serialization and import cannot write it.
use super::{admission, PortableBackup};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

// Inside the SLV1 encrypted body, not file magic or an alternate file format.
// Ordinary V1 bodies retain their exact bytes and remain readable.
const ACTIVE_V2: &[u8] = b"SLA2";

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(super) struct Digest(String);

impl TryFrom<String> for Digest {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() != 64
            || !value
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err("Invalid protected RDP pin.");
        }
        Ok(Self(value))
    }
}

impl From<Digest> for String {
    fn from(value: Digest) -> Self {
        value.0
    }
}

#[derive(Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LocalAuthority {
    pub(super) rdp_pins: BTreeMap<Digest, Digest>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ActivePayload<S = PortableBackup, A = LocalAuthority> {
    pub(super) settings: S,
    pub(super) authority: A,
}

pub(super) fn encode(
    settings: &PortableBackup,
    authority: &LocalAuthority,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let has_refs = settings.config.ssh_hosts.iter()
        .flat_map(crate::remote_desktop::credentials::references).next().is_some();
    if authority.rdp_pins.is_empty() && !has_refs {
        return admission::encode(settings);
    }
    settings.validate_settings(true)?;
    let old_references_only = settings.credentials.values().all(|s| s.ssh.is_empty() && s.rdp.is_empty() && s.vnc.is_empty());
    for host in &settings.config.ssh_hosts {
        let secrets = &settings.credentials[&host.id];
        for (present, secret) in [
            (host.credential_ref.is_some(), &secrets.ssh),
            (host.rdp.as_ref().is_some_and(|p| p.credential_ref.is_some()), &secrets.rdp),
            (host.vnc.as_ref().is_some_and(|p| p.credential_ref.is_some()), &secrets.vnc),
        ] {
            if (!old_references_only && present == secret.is_empty()) || secret.len() > 4096 {
                return Err(admission::SECRETS.into());
            }
        }
        if secrets.ssh.contains(['\n', '\r', '\0']) {
            return Err(admission::SECRETS.into());
        }
    }
    admission::canonical_json(
        &ActivePayload {
            settings,
            authority,
        },
        ACTIVE_V2,
    )
}

pub(super) fn decode(authenticated: &[u8]) -> Result<ActivePayload, String> {
    if authenticated.len() > admission::MAX_BYTES {
        return Err(admission::INVALID.into());
    }
    let ActivePayload {
        settings,
        authority,
    } = if let Some(rest) = authenticated.strip_prefix(ACTIVE_V2) {
        serde_json::from_slice(rest).map_err(|_| admission::INVALID)?
    } else {
        ActivePayload {
            settings: PortableBackup::from_bytes(authenticated)?,
            authority: LocalAuthority::default(),
        }
    };
    settings.validate_settings(authenticated.starts_with(ACTIVE_V2))?;
    if !authenticated.starts_with(ACTIVE_V2) && settings.credentials.values().any(|entry| !entry.ssh.is_empty() || !entry.rdp.is_empty() || !entry.vnc.is_empty()) {
        return Err(admission::SECRETS.into());
    }
    let encoded = Zeroizing::new(serde_json::to_vec(&settings.config).map_err(|_| admission::INVALID)?);
    let mut normalized = admission::admit_bound_for_runtime(&encoded)?;
    normalized.credentials = settings.credentials;
    let settings = normalized;
    // This checks the whole body, including duplicates in both maps,
    // ignored fields and changes from runtime settings normalization.
    if encode(&settings, &authority)?.as_slice() != authenticated {
        return Err(admission::LOSSY.into());
    }
    Ok(ActivePayload {
        settings,
        authority,
    })
}
