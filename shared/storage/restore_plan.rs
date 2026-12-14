//! The additive server-only rule shared by cold and ordinary review fixtures.
use crate::config::ConfigFile;

pub(super) const UNSUPPORTED_MERGE: &str =
    "Merge can only add new servers; existing records and other settings are unchanged.";

pub(super) fn add_new_servers(
    current: &mut ConfigFile,
    mut incoming: ConfigFile,
    defaults: &ConfigFile,
) -> Result<(), String> {
    let servers = std::mem::take(&mut incoming.servers);
    let value = |cfg: &ConfigFile| serde_json::to_value(cfg).map_err(|_| UNSUPPORTED_MERGE);
    if value(&incoming)? != value(defaults)?
        || servers
            .iter()
            .any(|server| current.servers.iter().any(|entry| entry.key == server.key))
    {
        return Err(UNSUPPORTED_MERGE.into());
    }
    current.servers.extend(servers);
    Ok(())
}
