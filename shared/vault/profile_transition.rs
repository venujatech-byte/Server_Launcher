//! Inactive-profile reservation on the same inode used by the active lease.

use super::{open_at, private_directory, private_file, same_inode, unsafe_layout, ProfileLease};
use std::{
    fs::File,
    io,
    sync::atomic::{AtomicU8, Ordering},
};

#[path = "profile_transition_source.rs"]
mod source;
pub use source::{PinnedLegacySource, StagedActivation};

const UNSTARTED: u8 = 0;
const PENDING: u8 = 1;
const PUBLISHED: u8 = 2;

#[derive(Clone, Copy)]
pub enum ProfileTransitionIntent {
    /// Existing legacy writes may coexist with other cooperating legacy writers.
    SharedLegacy,
    /// Exclude other cooperating holders for a possible first activation.
    ReserveActivation,
}

/// Advisory lease for an existing inactive Linux profile on a trusted local
/// filesystem. Only cooperating holders of the same directory inode contend.
/// Older executables and other writers do not participate automatically.
///
/// This guard does not find or create a profile, write settings, or prepare an
/// activation. It checks layout metadata, not source contents or durability.
pub struct ProfileTransitionLease {
    profile: File,
    intent: ProfileTransitionIntent,
    publication: AtomicU8,
}

impl ProfileTransitionLease {
    /// Without waiting, lock the existing private `server-launcher` directory
    /// below an already trusted config-home descriptor. No fallback or link is
    /// followed. Even an incomplete vault directory denies both intents.
    pub fn try_acquire(config_home: &File, intent: ProfileTransitionIntent) -> io::Result<Self> {
        // The config-home descriptor is already trusted; do not resolve
        // environment variables, aliases, or missing directories here.
        let profile = Self::open_profile(config_home)?;
        match intent {
            ProfileTransitionIntent::SharedLegacy => profile.try_lock_shared(),
            ProfileTransitionIntent::ReserveActivation => profile.try_lock(),
        }
        .map_err(io::Error::from)?;
        let gate = Self {
            profile,
            intent,
            publication: AtomicU8::new(UNSTARTED),
        };
        gate.recheck(config_home)?;

        // Check only while holding the lock. No stale pre-lock "inactive"
        // decision escapes. Even an empty/partial vault or dangling link
        // denies both first activation and further legacy writes.
        gate.require_inactive_layout()?;

        // No fallback files, and no following canonical servers.json links.
        // Migration must separately pin and compare its exact source generation.
        match open_at(&gate.profile, c"servers.json", libc::O_PATH) {
            Ok(source) => {
                private_file(&source)?;
            }
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && matches!(intent, ProfileTransitionIntent::SharedLegacy) => {}
            Err(error) => return Err(error),
        }
        Ok(gate)
    }

    fn require_inactive_layout(&self) -> io::Result<()> {
        match open_at(&self.profile, c".launcher-vault", libc::O_PATH) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(_) => Err(unsafe_layout()),
        }
    }

    fn open_profile(config_home: &File) -> io::Result<File> {
        let profile = open_at(
            config_home,
            c"server-launcher",
            libc::O_RDONLY | libc::O_DIRECTORY,
        )?;
        private_directory(&profile)?;
        Ok(profile)
    }

    /// Recheck the held profile inode against the current no-follow component
    /// below a trusted config-home descriptor. This is an identity check, not
    /// a check that the profile is still inactive.
    pub fn recheck(&self, config_home: &File) -> io::Result<()> {
        let current = Self::open_profile(config_home)?;
        same_inode(
            &private_directory(&self.profile)?,
            &private_directory(&current)?,
        )
    }

    fn begin_publication(&self) -> io::Result<()> {
        self.publication
            .compare_exchange(UNSTARTED, PENDING, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| unsafe_layout())
    }

    fn confirm_publication(&self) {
        self.publication.store(PUBLISHED, Ordering::Release);
    }

    /// Consume an exclusive reservation after the caller has independently
    /// completed a durable activation. Move the same locked descriptor into
    /// the active lease without releasing or reacquiring it. The current
    /// profile and complete active layout must still match. This does not
    /// authenticate settings. On error the reservation is dropped and no
    /// active lease is returned. Once descriptor staging has started, only
    /// successful publication enables promotion. Never reuse a stale state
    /// decision or fall back to legacy storage after an uncertain outcome.
    pub fn promote(self, config_home: &File) -> io::Result<ProfileLease> {
        if !matches!(self.intent, ProfileTransitionIntent::ReserveActivation)
            || self.publication.load(Ordering::Acquire) == PENDING
        {
            return Err(unsafe_layout());
        }
        self.recheck(config_home)?;
        let active = ProfileLease::from_locked_directory(self.profile)?;
        active.recheck(&Self::open_profile(config_home)?)?;
        Ok(active)
    }
}

#[cfg(test)]
#[path = "profile_transition_cases.rs"]
mod cases;
