use super::super::{check_generation, open_at, private_file, unsafe_layout};
use super::{ProfileTransitionIntent, ProfileTransitionLease};
use crate::vault::LIMIT;
use std::{
    fs::{File, Metadata},
    io::{self, Read},
    os::unix::fs::FileExt,
};
use zeroize::Zeroizing;

#[path = "profile_transition_activation.rs"]
mod activation;
pub use activation::{ReviewedMigration, StagedActivation};

/// A private canonical legacy file pinned under a live exclusive reservation.
/// The descriptor is read-only and neither the descriptor nor a writable
/// pathname is exposed. This is not protection against noncooperating writers.
pub struct PinnedLegacySource<'lease> {
    lease: &'lease ProfileTransitionLease,
    file: File,
    generation: Metadata,
    bytes: Zeroizing<Vec<u8>>,
}

impl ProfileTransitionLease {
    /// Capture the exact canonical source while this exclusive reservation
    /// is still inactive. This does not follow aliases or try any fallback.
    pub fn pin_legacy_source(&self, config_home: &File) -> io::Result<PinnedLegacySource<'_>> {
        if !matches!(self.intent, ProfileTransitionIntent::ReserveActivation) {
            return Err(unsafe_layout());
        }
        self.pin_legacy_for_review(config_home)
    }

    // Read-only pin for a before-restart check. This cannot stage a vault:
    // stage_at independently requires the exclusive activation intent.
    fn pin_legacy_for_review(&self, config_home: &File) -> io::Result<PinnedLegacySource<'_>> {
        self.recheck(config_home)?;
        self.require_inactive_layout()?;
        let entry = open_at(&self.profile, c"servers.json", libc::O_PATH)?;
        let generation = private_file(&entry)?;
        if generation.len() > LIMIT as u64 {
            return Err(unsafe_layout());
        }
        let file = open_at(
            &self.profile,
            c"servers.json",
            libc::O_RDONLY | libc::O_NONBLOCK,
        )?;
        check_generation(&generation, &file)?;
        let mut bytes = Zeroizing::new(Vec::new());
        (&file).take(generation.len() + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != generation.len() {
            return Err(unsafe_layout());
        }
        let pinned = PinnedLegacySource {
            lease: self,
            file,
            generation,
            bytes,
        };
        pinned.recheck(config_home)?;
        self.require_inactive_layout()?;
        Ok(pinned)
    }
}

impl PinnedLegacySource<'_> {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Compare both the current name/identity and the exact bytes. This can
    /// also be called after staging (when an incomplete vault already exists).
    /// Recheck at publication, and refuse to continue on any uncertainty.
    pub fn recheck(&self, config_home: &File) -> io::Result<()> {
        let check = || {
            self.lease.recheck(config_home)?;
            let entry = open_at(&self.lease.profile, c"servers.json", libc::O_PATH)?;
            check_generation(&self.generation, &entry)?;
            check_generation(&self.generation, &self.file)
        };
        check()?;
        let mut scratch = Zeroizing::new([0; 8192]);
        let mut offset = 0;
        for chunk in self.bytes.chunks(scratch.len()) {
            let buffer = &mut scratch[..chunk.len()];
            self.file.read_exact_at(buffer, offset)?;
            if buffer != chunk {
                return Err(unsafe_layout());
            }
            offset += chunk.len() as u64;
        }
        check()
    }
}
