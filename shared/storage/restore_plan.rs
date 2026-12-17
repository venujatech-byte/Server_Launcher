//! The additive server-only rule shared by cold and ordinary review fixtures.
use crate::config::{validate_ids, ConfigFile};
use std::collections::HashSet;

pub(super) const UNSUPPORTED_MERGE: &str =
    "No new server keys to add. Existing servers and settings are unchanged.";

pub(super) fn add_new_servers(
    current: &mut ConfigFile,
    mut incoming: ConfigFile,
) -> Result<(), String> {
    for config in [&*current, &incoming] {
        validate_ids(config)?;
        // The server editor trims keys. Never create two records that would
        // become the same identity as soon as one is edited.
        if config.servers.iter().any(|s| s.key.trim() != s.key) {
            return Err("Resolve whitespace in server keys before merging.".into());
        }
    }
    let existing: HashSet<_> = current.servers.iter().map(|s| s.key.as_str()).collect();
    incoming
        .servers
        .retain(|s| !existing.contains(s.key.as_str()));
    if incoming.servers.is_empty() {
        return Err(UNSUPPORTED_MERGE.into());
    }
    current.servers.extend(incoming.servers);
    Ok(())
}
