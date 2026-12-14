//! Test-only boundary for a cooperative legacy-to-active transition.
//! This is not connected to startup, legacy saving, or vault creation.

use super::{open_at, private_directory, private_file, same_inode, unsafe_layout};
use std::{fs::File, io};

#[derive(Clone, Copy)]
enum Intent {
    LegacyWrite,
    FirstActivation,
}

struct TransitionFixture {
    profile: File,
}

impl TransitionFixture {
    fn admit(config_home: &File, intent: Intent) -> io::Result<Self> {
        // The config-home descriptor is already trusted; do not resolve
        // environment variables, aliases, or missing directories here.
        let profile = Self::open_profile(config_home)?;
        match intent {
            Intent::LegacyWrite => profile.try_lock_shared(),
            Intent::FirstActivation => profile.try_lock(),
        }
        .map_err(io::Error::from)?;
        let gate = Self { profile };
        gate.recheck(config_home)?;

        // Check only while holding the lock. No stale pre-lock "inactive"
        // decision escapes. Even an empty/partial vault or dangling link
        // denies both first activation and further legacy writes.
        match open_at(&gate.profile, c".launcher-vault", libc::O_PATH) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(_) => return Err(unsafe_layout()),
        }

        // No fallback files, and no following canonical servers.json links.
        // The fixture only checks metadata; migration must also pin and
        // compare the exact source generation before publishing anything.
        match open_at(&gate.profile, c"servers.json", libc::O_PATH) {
            Ok(source) => {
                private_file(&source)?;
            }
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && matches!(intent, Intent::LegacyWrite) => {}
            Err(error) => return Err(error),
        }
        Ok(gate)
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

    fn recheck(&self, config_home: &File) -> io::Result<()> {
        let current = Self::open_profile(config_home)?;
        same_inode(
            &private_directory(&self.profile)?,
            &private_directory(&current)?,
        )
    }
}

#[path = "profile_transition_cases.rs"]
mod cases;
