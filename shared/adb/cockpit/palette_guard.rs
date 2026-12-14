// Linux metadata admission for the cockpit's backward-compatible standalone
// presentation. It is not an inherited credential or settings grant.
fn guarded_cockpit_preferences(
    xdg: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
    legacy: impl FnOnce() -> crate::config::ConfigFile,
    already_missing: impl FnOnce() -> crate::config::ConfigFile,
) -> Option<crate::config::ConfigFile> {
    use launcher_core::vault::profile::{ColdProfile, ConfigRoot, ConfigRootResolution::*};
    match ConfigRoot::resolve(xdg, home).ok()? {
        // There is no selected per-user path, so the original local path
        // behavior does not have a canonical file to retry.
        NoAbsoluteSelection => Some(legacy()),
        MissingRoot => {
            let config = already_missing();
            // No reservation exists on initial first use. Never retry the
            // canonical pathname, even if it appears while reading fallbacks.
            matches!(ConfigRoot::resolve(xdg, home), Ok(MissingRoot)).then_some(config)
        }
        Resolved(root) => {
            let ColdProfile::Inactive(_lease) = root.cold_profile().ok()? else {
                return None;
            };
            let config = legacy();
            root.recheck().ok()?;
            Some(config)
        }
    }
}

#[cfg(test)]
include!("palette_guard_fixture.rs");
