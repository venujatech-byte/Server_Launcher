//! Synthetic app restore review against the real rollback-first vault writer.
//! Not a live restore controller: no app, profile lease, migration, or providers.

use super::{
    migration_fixtures::{admit, preserves_source, StrictJson},
    ConfigFile, PortableBackup,
};
use launcher_core::vault::{self, UnlockedVault, Vault};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const SOURCE_CHANGED: &str = "Legacy source changed; review it again.";
const PLAN_CHANGED: &str = "Restore no longer matches its review.";
const UNSUPPORTED_MERGE: &str = "This fixture only admits additive server merges.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Merge,
    Replace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Legacy,
    EncryptedSnapshot,
}

#[derive(Debug, PartialEq, Eq)]
struct Preview {
    operation: Operation,
    format: Format,
    current_servers: usize,
    incoming_servers: usize,
    resulting_servers: usize,
}

enum SelectedSource {
    Legacy {
        path: PathBuf,
        exact: Zeroizing<Vec<u8>>,
    },
    // This owns the exact authenticated snapshot. It is not a path to open
    // again. A later file replacement cannot redirect user confirmation.
    EncryptedSnapshot(UnlockedVault),
}

impl SelectedSource {
    fn legacy(path: &Path) -> Result<Self, String> {
        Ok(Self::Legacy {
            exact: vault::read_legacy(path)?,
            path: path.into(),
        })
    }

    fn encrypted(path: &Path, passphrase: &str) -> Result<Self, String> {
        Ok(Self::EncryptedSnapshot(
            Vault::open(path)?.unlock(passphrase)?,
        ))
    }

    fn config(&self) -> Result<(Format, PortableBackup), String> {
        match self {
            Self::Legacy { path, exact } => {
                let current = vault::read_legacy(path)?;
                if current != *exact {
                    return Err(SOURCE_CHANGED.into());
                }
                Ok((Format::Legacy, admit(&current)?))
            }
            Self::EncryptedSnapshot(snapshot) => Ok((
                Format::EncryptedSnapshot,
                decode_portable(&snapshot.read()?)?,
            )),
        }
    }
}

fn encode(backup: &PortableBackup) -> Result<Zeroizing<Vec<u8>>, String> {
    backup.validate()?;
    // Config contains HashMaps. The review compares exact planned bytes,
    // so independent revalidation must order all object keys identically.
    let mut canonical = serde_json::to_value(backup).map_err(|_| PLAN_CHANGED)?;
    canonical.sort_all_objects();
    serde_json::to_vec(&canonical)
        .map(Zeroizing::new)
        .map_err(|_| PLAN_CHANGED.into())
}

fn decode_portable(data: &[u8]) -> Result<PortableBackup, String> {
    let StrictJson(exact) = serde_json::from_slice(data).map_err(|_| PLAN_CHANGED)?;
    let backup = PortableBackup::from_bytes(data)?;
    if backup
        .credentials
        .values()
        .any(|entry| !entry.ssh.is_empty() || !entry.rdp.is_empty() || !entry.vnc.is_empty())
    {
        return Err("Saved credentials are outside this restore fixture.".into());
    }
    let typed = serde_json::to_value(&backup).map_err(|_| PLAN_CHANGED)?;
    if !preserves_source(&exact, &typed) {
        return Err(PLAN_CHANGED.into());
    }
    Ok(backup)
}

fn plan(
    mut current: PortableBackup,
    mut incoming: PortableBackup,
    operation: Operation,
    format: Format,
) -> Result<(Preview, PortableBackup), String> {
    let current_servers = current.config.servers.len();
    let incoming_servers = incoming.config.servers.len();
    let candidate = match operation {
        Operation::Replace => incoming,
        Operation::Merge => {
            // Don't infer an overwrite/credential/schema policy from a partial
            // fixture. Full merge deliberately requires its own verified plan.
            let servers = std::mem::take(&mut incoming.config.servers);
            let defaults = serde_json::to_value(ConfigFile::default()).map_err(|_| PLAN_CHANGED)?;
            let remaining = serde_json::to_value(incoming.config).map_err(|_| PLAN_CHANGED)?;
            if remaining != defaults {
                return Err(UNSUPPORTED_MERGE.into());
            }
            for server in servers {
                if current
                    .config
                    .servers
                    .iter()
                    .any(|entry| entry.key == server.key)
                {
                    return Err(UNSUPPORTED_MERGE.into());
                }
                current.config.servers.push(server);
            }
            current
        }
    };
    let preview = Preview {
        operation,
        format,
        current_servers,
        incoming_servers,
        resulting_servers: candidate.config.servers.len(),
    };
    Ok((preview, candidate))
}

struct Review {
    preview: Preview,
    source: SelectedSource,
    // Never substitute a newly opened destination at confirmation. The
    // existing vault writer checks this held session's generation under lock.
    destination: UnlockedVault,
    reviewed_destination: Zeroizing<Vec<u8>>,
    reviewed_candidate: Zeroizing<Vec<u8>>,
}

impl Review {
    fn stage(
        destination: UnlockedVault,
        source: SelectedSource,
        operation: Operation,
    ) -> Result<Self, String> {
        let reviewed_destination = destination.read()?;
        let current = decode_portable(&reviewed_destination)?;
        let (format, incoming) = source.config()?;
        let (preview, candidate) = plan(current, incoming, operation, format)?;
        let reviewed_candidate = encode(&candidate)?;
        Ok(Self {
            preview,
            source,
            destination,
            reviewed_destination,
            reviewed_candidate,
        })
    }

    fn commit(mut self, approved: Operation) -> Result<PathBuf, String> {
        if approved != self.preview.operation {
            return Err(PLAN_CHANGED.into());
        }

        let exact_destination = self.destination.read()?;
        if exact_destination != self.reviewed_destination {
            return Err(PLAN_CHANGED.into());
        }
        let (format, incoming) = self.source.config()?;
        let (preview, candidate) = plan(
            decode_portable(&exact_destination)?,
            incoming,
            approved,
            format,
        )?;
        let candidate = encode(&candidate)?;
        if preview != self.preview || candidate != self.reviewed_candidate {
            return Err(PLAN_CHANGED.into());
        }

        // The real writer authenticates the old generation, applies its CAS
        // under the writer lock and persists authenticated rollback first.
        self.destination.replace_with_rollback(&candidate)
    }
}

const PASS: &str = "disposable restore fixture";
const ORIGINAL: &[u8] = br#"{"servers":[{"key":"a","name":"A","command":"unused","extension":{"future":true}}],"ssh_hosts":[],"future_settings":{"value":7}}"#;
const INCOMING: &[u8] =
    br#"{"servers":[{"key":"b","name":"B","command":"unused"}],"ssh_hosts":[]}"#;
const DIFFERENT: &[u8] =
    br#"{"servers":[{"key":"c","name":"C","command":"unused"}],"ssh_hosts":[]}"#;

fn payload(settings: &[u8]) -> Zeroizing<Vec<u8>> {
    encode(&admit(settings).unwrap()).unwrap()
}

#[test]
fn legacy_review_rejects_wrong_operation_or_changed_bytes_even_if_counts_match() {
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("destination.slvault");
    let legacy = dir.path().join("incoming.json");
    let session = Vault::create(&destination, PASS, &payload(ORIGINAL)).unwrap();
    std::fs::write(&legacy, INCOMING).unwrap();
    let encrypted_before = std::fs::read(&destination).unwrap();

    let reviewed = Review::stage(
        session,
        SelectedSource::legacy(&legacy).unwrap(),
        Operation::Replace,
    )
    .unwrap();
    assert_eq!(
        reviewed.preview,
        Preview {
            operation: Operation::Replace,
            format: Format::Legacy,
            current_servers: 1,
            incoming_servers: 1,
            resulting_servers: 1,
        }
    );
    assert_eq!(reviewed.commit(Operation::Merge).unwrap_err(), PLAN_CHANGED);
    assert_eq!(std::fs::read(&destination).unwrap(), encrypted_before);

    let session = Vault::open(&destination).unwrap().unlock(PASS).unwrap();
    let reviewed = Review::stage(
        session,
        SelectedSource::legacy(&legacy).unwrap(),
        Operation::Replace,
    )
    .unwrap();
    std::fs::write(&legacy, [INCOMING, b"\n"].concat()).unwrap();
    assert_eq!(
        reviewed.commit(Operation::Replace).unwrap_err(),
        SOURCE_CHANGED
    );
    assert_eq!(std::fs::read(&destination).unwrap(), encrypted_before);
    assert!(!dir.path().join("backups").exists());

    let session = Vault::open(&destination).unwrap().unlock(PASS).unwrap();
    let reviewed = Review::stage(
        session,
        SelectedSource::legacy(&legacy).unwrap(),
        Operation::Replace,
    )
    .unwrap();
    let rollback = reviewed.commit(Operation::Replace).unwrap();
    let saved = Vault::open(&destination)
        .unwrap()
        .unlock(PASS)
        .unwrap()
        .read()
        .unwrap();
    let previous = Vault::open(&rollback)
        .unwrap()
        .unlock(PASS)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(saved, payload(INCOMING));
    assert_eq!(previous, payload(ORIGINAL));
    assert_eq!(std::fs::read(&legacy).unwrap(), [INCOMING, b"\n"].concat());
}

#[test]
fn merge_uses_the_reviewed_encrypted_snapshot_and_keeps_authenticated_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("destination.slvault");
    let source = dir.path().join("incoming.slbackup");
    let session = Vault::create(&destination, PASS, &payload(ORIGINAL)).unwrap();
    let mut source_writer = Vault::create(&source, PASS, &payload(INCOMING)).unwrap();
    let reviewed = Review::stage(
        session,
        SelectedSource::encrypted(&source, PASS).unwrap(),
        Operation::Merge,
    )
    .unwrap();
    assert_eq!(
        reviewed.preview,
        Preview {
            operation: Operation::Merge,
            format: Format::EncryptedSnapshot,
            current_servers: 1,
            incoming_servers: 1,
            resulting_servers: 2,
        }
    );

    source_writer.save(&payload(DIFFERENT)).unwrap();
    let rollback = reviewed.commit(Operation::Merge).unwrap();
    let previous = Vault::open(&rollback)
        .unwrap()
        .unlock(PASS)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(previous, payload(ORIGINAL));
    let current = Vault::open(&destination)
        .unwrap()
        .unlock(PASS)
        .unwrap()
        .read()
        .unwrap();
    let restored = decode_portable(&current).unwrap();
    assert_eq!(
        restored
            .config
            .servers
            .iter()
            .map(|server| server.key.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(preserves_source(
        &serde_json::json!({"future_settings":{"value":7}}),
        &serde_json::to_value(&restored.config).unwrap(),
    ));
    assert_eq!(source_writer.read().unwrap(), payload(DIFFERENT));
}

#[test]
fn stale_generation_or_blocked_rollback_does_not_publish() {
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("destination.slvault");
    let legacy = dir.path().join("incoming.json");
    let original = payload(ORIGINAL);
    let session = Vault::create(&destination, PASS, &original).unwrap();
    std::fs::write(&legacy, INCOMING).unwrap();
    let mut competing_writer = Vault::open(&destination).unwrap().unlock(PASS).unwrap();
    let reviewed = Review::stage(
        session,
        SelectedSource::legacy(&legacy).unwrap(),
        Operation::Replace,
    )
    .unwrap();

    competing_writer.save(&original).unwrap(); // Same plaintext, newer authenticated generation.
    let encrypted_before = std::fs::read(&destination).unwrap();
    assert!(reviewed
        .commit(Operation::Replace)
        .unwrap_err()
        .contains("Vault changed"));
    assert_eq!(std::fs::read(&destination).unwrap(), encrypted_before);
    assert!(!dir.path().join("backups").exists());

    let blocked = dir.path().join("backups");
    std::fs::write(&blocked, b"unrelated fixture; do not touch").unwrap();
    let reviewed = Review::stage(
        competing_writer,
        SelectedSource::legacy(&legacy).unwrap(),
        Operation::Replace,
    )
    .unwrap();
    assert!(reviewed
        .commit(Operation::Replace)
        .unwrap_err()
        .contains("backup directory"));
    assert_eq!(std::fs::read(&destination).unwrap(), encrypted_before);
    assert_eq!(
        std::fs::read(&blocked).unwrap(),
        b"unrelated fixture; do not touch"
    );
    assert!(!dir.path().join(".launcher-vault").exists());
}

#[test]
fn fixture_merge_declines_existing_keys_and_settings_outside_server_records() {
    for input in [
        ORIGINAL,
        br#"{"servers":[{"key":"a","name":"Changed","command":"unused"}],"ssh_hosts":[]}"#,
        br#"{"servers":[{"key":"b","name":"New","command":"unused"}],"ssh_hosts":[],"theme":"dark"}"#,
    ] {
        let result = plan(admit(ORIGINAL).unwrap(), admit(input).unwrap(), Operation::Merge, Format::Legacy);
        assert!(matches!(result, Err(reason) if reason == UNSUPPORTED_MERGE));
    }
}

#[test]
fn revalidated_candidate_uses_identical_bytes_for_unordered_config_maps() {
    let before = br#"{"servers":[{"key":"svc","name":"Svc","command":"unused","env":{"Z":"z","A":"a"},"headers":{"Z":"z","A":"a"}}],"ssh_hosts":[]}"#;
    let after = br#"{"ssh_hosts":[],"servers":[{"command":"unused","name":"Svc","key":"svc","headers":{"A":"a","Z":"z"},"env":{"A":"a","Z":"z"}}]}"#;
    assert_eq!(payload(before), payload(after));
}
