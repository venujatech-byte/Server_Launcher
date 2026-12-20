use super::*;
use crate::vault::{os_key, random, wrap, ConvenienceMode, ConvenienceSlot, CONVENIENCE};
use crate::credential_store::{self, Scope};
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    fs::File,
    io::{ErrorKind, Read, Seek, Write},
    time::{SystemTime, UNIX_EPOCH},
};

const RETRY: &str = "Wait before trying the PIN again, or enter the vault password.";

fn convenience_key(os: &Key, mode: ConvenienceMode, pin: Option<&str>) -> Result<Key> {
    match (mode, pin) {
        (ConvenienceMode::Automatic, None) => Ok(Zeroizing::new(**os)),
        (ConvenienceMode::Pin, Some(pin))
            if pin.len() == 4 && pin.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            let mut hash = Sha256::new();
            hash.update(b"Server Launcher OS-backed PIN v1");
            hash.update(&os[..]);
            hash.update(pin.as_bytes());
            Ok(Zeroizing::new(hash.finalize().into()))
        }
        _ => Err(INVALID.into()),
    }
}

impl Header {
    fn convenience_mode(&self) -> ConvenienceMode {
        self.convenience.as_ref().map_or(ConvenienceMode::Password, |slot| slot.mode)
    }
}

// The OS store and private profile trust the logged-in OS account. This
// counter throttles ordinary launcher attempts across process restarts.
fn begin_pin_attempt(directory: &File, reference: &str) -> Result<File> {
    let name = CString::new(format!(".pin-attempt-{:x}", Sha256::digest(reference.as_bytes())))
        .map_err(|_| RETRY)?;
    let mut file = match open_at(directory, &name, libc::O_RDWR | libc::O_NONBLOCK) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let mut initial = create_private_at(directory, &name).map_err(|_| RETRY)?;
            initial.write_all(&[0; 9]).and_then(|()| initial.sync_all())
                .and_then(|()| directory.sync_all()).map_err(|_| RETRY)?;
            open_at(directory, &name, libc::O_RDWR | libc::O_NONBLOCK).map_err(|_| RETRY)?
        }
        Err(_) => return Err(RETRY.into()),
    };
    if private_file(&file).map_err(|_| RETRY)?.len() != 9 {
        return Err(RETRY.into());
    }
    let mut state = [0; 9];
    file.read_exact(&mut state).map_err(|_| RETRY)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| RETRY)?.as_secs();
    let until = u64::from_le_bytes(state[1..].try_into().map_err(|_| RETRY)?);
    if now < until {
        return Err(RETRY.into());
    }
    state[0] = state[0].saturating_add(1).min(5);
    let deadline = now.saturating_add(1 << state[0]);
    state[1..].copy_from_slice(&deadline.to_le_bytes());
    file.rewind().and_then(|()| file.write_all(&state))
        .and_then(|()| file.sync_all()).map_err(|_| RETRY)?;
    Ok(file)
}

pub(super) fn authenticate_convenience(
    envelope: &Envelope,
    pin: Option<&str>,
    directory: &File,
    reveal: bool,
) -> Result<(Key, Zeroizing<Vec<u8>>)> {
    let slot = if reveal { envelope.header.reveal_pin.as_ref().or_else(|| envelope.header.convenience.as_ref().filter(|s| s.mode == ConvenienceMode::Pin)) } else { envelope.header.convenience.as_ref() }.ok_or(INVALID)?;
    if !envelope.header.password_mode() {
        return Err(INVALID.into());
    }
    // Reject malformed input before changing the attempt counter. A four-digit
    // PIN uses the independently generated OS secret, never a PIN-only KEK.
    if slot.mode == ConvenienceMode::Pin
        && !pin.is_some_and(|pin| pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(INVALID.into());
    }
    let attempt = if slot.mode == ConvenienceMode::Pin {
        Some(begin_pin_attempt(directory, &slot.reference)?)
    } else {
        None
    };
    let key = unwrap_slot(&slot.slot, &convenience_key(&os_key(&slot.reference)?, slot.mode, pin)?, CONVENIENCE)?;
    let payload = authenticate_payload(&envelope.header, &envelope.tag, &envelope.body, &key)?;
    if let Some(mut file) = attempt {
        file.rewind().and_then(|()| file.write_all(&[0; 9]))
            .and_then(|()| file.sync_all()).map_err(|_| RETRY)?;
    }
    Ok((key, payload))
}

impl ConfigRoot {
    // The startup hint comes from an unauthenticated header. Only an actual
    // unlock authenticates its contents and grants a live settings session.
    pub fn convenience_mode(&self) -> Result<ConvenienceMode> {
        match self.cold_profile().map_err(|_| INVALID)? {
            ColdProfile::Inactive(_) => Ok(ConvenienceMode::Password),
            ColdProfile::Protected(lease) => lease.convenience_mode(),
        }
    }
}

impl ProtectedProfileLease {
    pub fn convenience_mode(&self) -> Result<ConvenienceMode> {
        let current = profile_at(&self.root).map_err(|_| INVALID)?;
        self.active.read_checked(&current, |file| {
            Ok(read_envelope(file)?.header.convenience_mode())
        })
    }

    pub fn unlock_convenience(self, pin: Option<&str>) -> Result<(ProtectedProfileSession, Zeroizing<Vec<u8>>)> {
        let directory = open_at(&self.active.layout.vault, c".", libc::O_RDONLY | libc::O_DIRECTORY)
            .map_err(|_| INVALID)?;
        self.authenticate(|file| {
            let envelope = read_envelope(file)?;
            let (key, payload) = authenticate_convenience(&envelope, pin, &directory, false)?;
            Ok((envelope, key, payload))
        })
    }
}

impl ProtectedProfileSession {
    pub fn convenience_mode(&self) -> ConvenienceMode {
        self.header.convenience_mode()
    }

    pub fn verify_password(&self, password: &str) -> Result<()> {
        Factor::Password(password).open(&self.current_envelope()?).map(drop)
    }

    pub fn has_pin(&self) -> bool {
        self.header.reveal_pin.is_some() || self.convenience_mode() == ConvenienceMode::Pin
    }

    pub fn verify_pin(&self, pin: &str) -> Result<()> {
        authenticate_convenience(&self.current_envelope()?, Some(pin), &self.vault_directory()?, true).map(drop)
    }

    pub fn set_convenience(
        self,
        home: &Path,
        current: &str,
        mode: ConvenienceMode,
        pin: Option<&str>,
    ) -> KeyChangeOutcome<Self> {
        self.update_convenience(home, Factor::Password(current), mode, pin)
    }

    // PIN authorization may only turn off startup sign-in, retaining the viewing PIN.
    pub fn disable_sign_in_with_pin(self, home: &Path, pin: &str) -> KeyChangeOutcome<Self> {
        let Ok(directory) = self.vault_directory() else {
            return KeyChangeOutcome::ReopenRequired;
        };
        self.update_convenience(home, Factor::ViewingPin(pin, &directory), ConvenienceMode::Automatic, None)
    }

    fn update_convenience(
        self,
        home: &Path,
        authorization: Factor<'_>,
        mode: ConvenienceMode,
        pin: Option<&str>,
    ) -> KeyChangeOutcome<Self> {
        use KeyChangeOutcome::{Changed, Rejected};
        let old: Vec<_> = self.header.convenience.iter().chain(self.header.reveal_pin.iter()).map(|slot| slot.reference.clone()).collect();
        let mut created = Vec::new();
        let result = self.edit_factor(home, authorization, |session, disk| {
            authorization.open(disk)?;
            let mut header = disk.header.clone();
            let mut create_slot = |mode, pin| -> Result<ConvenienceSlot> {
                let secret: Key = Zeroizing::new(random()?);
                let kek = convenience_key(&secret, mode, pin)?;
                let slot = wrap(&session.key, &kek, CONVENIENCE)?;
                let reference = credential_store::store(&secret[..], Scope::Vault)?;
                created.push(reference.clone());
                let verified = convenience_key(&os_key(&reference)?, mode, pin)?;
                if unwrap_slot(&slot, &verified, CONVENIENCE)?.as_slice() != session.key.as_slice() {
                    return Err(INVALID.into());
                }
                Ok(ConvenienceSlot { mode, reference, slot })
            };
            let existing_pin = header.reveal_pin.take().or_else(|| header.convenience.as_ref().filter(|slot| slot.mode == ConvenienceMode::Pin).cloned());
            let pin_slot = if pin.is_some() { Some(create_slot(ConvenienceMode::Pin, pin)?) } else { existing_pin };
            header.convenience = match mode {
                ConvenienceMode::Password => None,
                ConvenienceMode::Pin => Some(pin_slot.clone().ok_or(INVALID)?),
                ConvenienceMode::Automatic => Some(create_slot(ConvenienceMode::Automatic, None)?),
            };
            header.reveal_pin = if mode == ConvenienceMode::Pin { None } else { pin_slot };
            Ok(header)
        });
        if let Changed(session) = &result {
            for reference in old {
                if !session.header.convenience.iter().chain(session.header.reveal_pin.iter()).any(|slot| slot.reference == reference) {
                    let _ = credential_store::discard_vault(&reference);
                }
            }
        } else if matches!(&result, Rejected(_)) {
            for reference in created { let _ = credential_store::discard_vault(&reference); }
        }
        result
    }
}

#[cfg(test)]
#[test]
fn pin_slot_needs_exact_os_secret_and_pin() {
    let os = Zeroizing::new([42; 32]);
    let data = Zeroizing::new([7; 32]);
    let slot = wrap(&data, &convenience_key(&os, ConvenienceMode::Pin, Some("0123")).unwrap(), CONVENIENCE).unwrap();
    assert_eq!(*unwrap_slot(&slot, &convenience_key(&os, ConvenienceMode::Pin, Some("0123")).unwrap(), CONVENIENCE).unwrap(), *data);
    assert!(unwrap_slot(&slot, &convenience_key(&os, ConvenienceMode::Pin, Some("0124")).unwrap(), CONVENIENCE).is_err());
    assert!(unwrap_slot(&slot, &convenience_key(&Zeroizing::new([41; 32]), ConvenienceMode::Pin, Some("0123")).unwrap(), CONVENIENCE).is_err());
    assert!(convenience_key(&os, ConvenienceMode::Pin, Some("123")).is_err());
    assert!(convenience_key(&os, ConvenienceMode::Automatic, Some("0123")).is_err());
}

#[cfg(test)]
#[test]
fn pin_attempt_delay_survives_reopening_the_directory() {
    let temp = tempfile::tempdir().unwrap();
    let directory = File::open(temp.path()).unwrap();
    let mut attempt = begin_pin_attempt(&directory, "fixture").unwrap();
    assert!(begin_pin_attempt(&File::open(temp.path()).unwrap(), "fixture").is_err());
    // Simulate a completed delay without relying on wall-clock sleeps.
    attempt.rewind().unwrap();
    attempt.write_all(&[1, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    attempt.sync_all().unwrap();
    let mut next = begin_pin_attempt(&File::open(temp.path()).unwrap(), "fixture").unwrap();
    next.rewind().unwrap();
    let mut state = [0; 9];
    next.read_exact(&mut state).unwrap();
    assert_eq!(state[0], 2);
}
