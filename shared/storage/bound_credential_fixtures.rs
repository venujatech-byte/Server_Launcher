//! Exact current saved-authentication bindings, with a synthetic provider only.
//! No provider fallback, native access, profile I/O, or activation is permitted.

use super::{
    admission::{preserves_source, StrictJson},
    BackupSecrets, ConfigFile, PortableBackup,
};
use crate::{
    remote_desktop::credentials::{exact_migration_fixture_target, DesktopProtocol},
    ssh_credentials,
};
use std::collections::{BTreeMap, HashSet};
use zeroize::Zeroizing;

const INVALID: &str = "Expected complete, lossless typed settings.";
const REFERENCE: &str = "A saved reference is empty or duplicated.";
const UNAVAILABLE: &str = "A saved credential was unavailable at its exact binding.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LocalAccount {
    FixtureOwner,
    OtherAccount,
}

#[derive(Clone, Copy)]
enum Slot {
    Ssh,
    Rdp,
    Vnc,
}

struct Request<'a> {
    host: &'a str,
    slot: Slot,
    reference: &'a str,
    binding: String,
}

fn admit_with_provider(
    source: &[u8],
    account: LocalAccount,
    mut fetch: impl FnMut(LocalAccount, &str, &str) -> Option<Zeroizing<String>>,
) -> Result<PortableBackup, String> {
    let StrictJson(raw) = serde_json::from_slice(source).map_err(|_| INVALID)?;
    if !["servers", "ssh_hosts"]
        .into_iter()
        .all(|name| raw.get(name).is_some_and(serde_json::Value::is_array))
        || raw.get("backup_version").is_some()
        || raw.get("credentials").is_some()
    {
        return Err(INVALID.into());
    }
    let mut config: ConfigFile = serde_json::from_slice(source).map_err(|_| INVALID)?;
    crate::config::validate_ids(&config)?;
    // Any ignored nested field, including an inline RDP/VNC password, is
    // refused before consulting a provider rather than stripped incidentally.
    let typed = serde_json::to_value(&config).map_err(|_| INVALID)?;
    if !preserves_source(&raw, &typed) {
        return Err(INVALID.into());
    }

    let mut seen = HashSet::new();
    let mut requests = Vec::new();
    let mut credentials = BTreeMap::new();
    for host in &config.ssh_hosts {
        credentials.insert(
            host.id.clone(),
            BackupSecrets {
                ssh: String::new(),
                rdp: String::new(),
                vnc: String::new(),
            },
        );
        // Use the application's actual enumeration for all presence and
        // duplicate checks, not a second list of protected host schema fields.
        if crate::remote_desktop::credentials::references(host)
            .any(|reference| reference.trim().is_empty() || !seen.insert(reference))
        {
            return Err(REFERENCE.into());
        }
        if let Some(reference) = &host.credential_ref {
            requests.push(Request {
                host: &host.id,
                slot: Slot::Ssh,
                reference,
                binding: ssh_credentials::binding(host),
            });
        }
        for (protocol, slot) in [
            (DesktopProtocol::Rdp, Slot::Rdp),
            (DesktopProtocol::Vnc, Slot::Vnc),
        ] {
            if let Some((reference, binding)) = exact_migration_fixture_target(host, protocol)? {
                requests.push(Request {
                    host: &host.id,
                    slot,
                    reference,
                    binding,
                });
            }
        }
    }
    assert_eq!(
        requests.len(),
        seen.len(),
        "every typed reference needs exactly one slot"
    );

    for request in requests {
        let mut secret = fetch(account, request.reference, &request.binding)
            .filter(|secret| !secret.is_empty())
            .ok_or(UNAVAILABLE)?;
        let mapped = credentials.get_mut(request.host).ok_or(INVALID)?;
        let field = match request.slot {
            Slot::Ssh => &mut mapped.ssh,
            Slot::Rdp => &mut mapped.rdp,
            Slot::Vnc => &mut mapped.vnc,
        };
        *field = std::mem::take(&mut *secret);
    }

    // Strip modeled OS references only after every exact lookup succeeds.
    // The source is borrowed, and a partial candidate is never returned.
    for host in &mut config.ssh_hosts {
        host.credential_ref = None;
        if let Some(profile) = &mut host.rdp {
            profile.credential_ref = None;
        }
        if let Some(profile) = &mut host.vnc {
            profile.credential_ref = None;
        }
    }
    let portable = PortableBackup {
        backup_version: 1,
        config,
        credentials,
    };
    portable.validate()?;
    Ok(portable)
}

const SOURCE: &[u8] = br#"{
    "servers":[{"key":"fixture","name":"Fixture","command":"unused","future":{"keep":1}}],
    "ssh_hosts":[
        {"id":"a","name":"First","host":"same.example.invalid","user":"remote-user","credential_ref":"ref-ssh-a",
         "rdp":{"username":"ignored","same_username_as_ssh":true,"domain":"test-domain","gateway":"rdg.example.invalid","credential_ref":"ref-rdp-a"},
         "vnc":{"username":"other-remote-user","port":5902,"credential_ref":"ref-vnc-a"}},
        {"id":"b","name":"Second","host":"same.example.invalid","user":"remote-user","credential_ref":"ref-ssh-b"}
    ],
    "future_scope":{"keep":["unchanged"]}
}"#;

struct ProviderRecord {
    account: LocalAccount,
    reference: String,
    binding: String,
    synthetic: &'static str,
}

fn fake_store() -> Vec<ProviderRecord> {
    let expected: ConfigFile = serde_json::from_slice(SOURCE).unwrap();
    let a = &expected.ssh_hosts[0];
    let b = &expected.ssh_hosts[1];
    let record = |reference: &str, binding, synthetic| ProviderRecord {
        account: LocalAccount::FixtureOwner,
        reference: reference.into(),
        binding,
        synthetic,
    };
    let (rdp, rdp_binding) = exact_migration_fixture_target(a, DesktopProtocol::Rdp)
        .unwrap()
        .unwrap();
    let (vnc, vnc_binding) = exact_migration_fixture_target(a, DesktopProtocol::Vnc)
        .unwrap()
        .unwrap();
    vec![
        record("ref-ssh-a", ssh_credentials::binding(a), "synthetic SSH A"),
        record(rdp, rdp_binding, "synthetic RDP A"),
        record(vnc, vnc_binding, "synthetic VNC A"),
        record("ref-ssh-b", ssh_credentials::binding(b), "synthetic SSH B"),
    ]
}

impl ProviderRecord {
    fn fetch(
        store: &[Self],
        account: LocalAccount,
        reference: &str,
        binding: &str,
    ) -> Option<Zeroizing<String>> {
        store
            .iter()
            .find(|entry| {
                entry.account == account && entry.reference == reference && entry.binding == binding
            })
            .map(|entry| Zeroizing::new(entry.synthetic.to_owned()))
    }
}

#[test]
fn assigned_slots_survive_the_exact_portable_projection_without_touching_source() {
    let input = SOURCE.to_vec();
    let provider = fake_store();
    let mut lookups = 0;
    let admitted = admit_with_provider(
        &input,
        LocalAccount::FixtureOwner,
        |account, id, binding| {
            lookups += 1;
            ProviderRecord::fetch(&provider, account, id, binding)
        },
    )
    .unwrap();
    assert_eq!(lookups, 4);

    // Strictly in memory; no plaintext fixture file, archive or profile write.
    let encoded = Zeroizing::new(serde_json::to_vec(&admitted).unwrap());
    let decoded = PortableBackup::from_bytes(&encoded).unwrap();
    assert_eq!(&decoded.credentials["a"].ssh, "synthetic SSH A");
    assert_eq!(&decoded.credentials["a"].rdp, "synthetic RDP A");
    assert_eq!(&decoded.credentials["a"].vnc, "synthetic VNC A");
    assert_eq!(&decoded.credentials["b"].ssh, "synthetic SSH B");
    assert!(decoded.credentials["b"].rdp.is_empty() && decoded.credentials["b"].vnc.is_empty());
    assert!(decoded.config.ssh_hosts.iter().all(|host| {
        crate::remote_desktop::credentials::references(host)
            .next()
            .is_none()
    }));
    let mut expected: serde_json::Value = serde_json::from_slice(SOURCE).unwrap();
    for host in expected["ssh_hosts"].as_array_mut().unwrap() {
        host.as_object_mut().unwrap().remove("credential_ref");
        for name in ["rdp", "vnc"] {
            if let Some(profile) = host.get_mut(name) {
                profile.as_object_mut().unwrap().remove("credential_ref");
            }
        }
    }
    assert!(preserves_source(
        &expected,
        &serde_json::to_value(&decoded.config).unwrap()
    ));
    assert_eq!(input, SOURCE);
}

#[test]
fn wrong_scope_missing_or_swapped_bindings_return_no_candidate() {
    let good = fake_store();
    let attempt = |input: &[u8], account, provider: &[ProviderRecord]| {
        let original = input.to_vec();
        let result = admit_with_provider(input, account, |account, id, binding| {
            ProviderRecord::fetch(provider, account, id, binding)
        });
        assert!(matches!(result, Err(reason) if reason == UNAVAILABLE));
        assert_eq!(input, original);
    };
    attempt(SOURCE, LocalAccount::OtherAccount, &good);
    attempt(SOURCE, LocalAccount::FixtureOwner, &good[..3]);
    let modify = |edit: fn(&mut serde_json::Value)| {
        let mut cfg: serde_json::Value = serde_json::from_slice(SOURCE).unwrap();
        edit(&mut cfg);
        attempt(
            &serde_json::to_vec(&cfg).unwrap(),
            LocalAccount::FixtureOwner,
            &good,
        );
    };
    modify(|cfg| {
        cfg["ssh_hosts"][0]["credential_ref"] = "ref-ssh-b".into();
        cfg["ssh_hosts"][1]["credential_ref"] = "ref-ssh-a".into();
    });
    modify(|cfg| {
        cfg["ssh_hosts"][0]["rdp"]["credential_ref"] = "ref-vnc-a".into();
        cfg["ssh_hosts"][0]["vnc"]["credential_ref"] = "ref-rdp-a".into();
    });
    modify(|cfg| cfg["ssh_hosts"][0]["user"] = "different-ssh-user".into());
    modify(|cfg| cfg["ssh_hosts"][0]["rdp"]["domain"] = "different-rdp-domain".into());
    modify(|cfg| cfg["ssh_hosts"][0]["vnc"]["username"] = "different-vnc-user".into());
}

#[test]
fn duplicate_or_lossy_sources_fail_before_provider_lookup() {
    let mut raw: serde_json::Value = serde_json::from_slice(SOURCE).unwrap();
    raw["ssh_hosts"][1]["credential_ref"] = "ref-ssh-a".into();
    let duplicate = serde_json::to_vec(&raw).unwrap();
    raw["ssh_hosts"][1]["credential_ref"] = "ref-ssh-b".into();
    raw["ssh_hosts"][0]["rdp"]["password"] = "synthetic inline".into();
    let lossy = serde_json::to_vec(&raw).unwrap();
    for input in [
        duplicate.as_slice(),
        lossy.as_slice(),
        br#"{"servers":[],"ssh_hosts":[{"id":"a","id":"second","name":"A","host":"only.example.invalid"}]}"#,
    ] {
        let before = input.to_vec();
        let result = admit_with_provider(input, LocalAccount::FixtureOwner, |_, _, _| {
            panic!("invalid settings must not consult the provider")
        });
        assert!(result.is_err());
        assert_eq!(input, before);
    }
}
