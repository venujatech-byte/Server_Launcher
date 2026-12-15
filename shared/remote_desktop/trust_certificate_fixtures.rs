//! Disposable test certificates and local TLS fixtures. Tests use byte buffers
//! or an anonymous Unix socket pair, never a network peer or credentials.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use rustls::{
    pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer},
    time_provider::TimeProvider,
    ClientConfig, ClientConnection, ServerConfig, ServerConnection,
};

const ROOT: &str = "MIIBxTCCAWugAwIBAgIUD5MP01xSShEPgTCvTx5/BKXuQdAwCgYIKoZIzj0EAwIwLzEtMCsGA1UEAwwkU2VydmVyIExhdW5jaGVyIERpc3Bvc2FibGUgVGVzdCBSb290MCAXDTI2MTIxNTA4MDgyOVoYDzIwNzYwMzI3MDgwODI5WjAvMS0wKwYDVQQDDCRTZXJ2ZXIgTGF1bmNoZXIgRGlzcG9zYWJsZSBUZXN0IFJvb3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAATn7KA6EsmBVZ2ikkqjIljPLBaxk1S88k4sMEzYilBMpeaFOhjardR2LLEVjnKpGfAd16qJGBSZzrprTCUMXhx8o2MwYTAdBgNVHQ4EFgQU0lwT1ofJSZtEspgOVv1Ae3AU6bwwHwYDVR0jBBgwFoAU0lwT1ofJSZtEspgOVv1Ae3AU6bwwDwYDVR0TAQH/BAUwAwEB/zAOBgNVHQ8BAf8EBAMCAQYwCgYIKoZIzj0EAwIDSAAwRQIgN28fU/MWQBNJ+w4HGVj9zF52LHwjcPqQI4Zq4paeATUCIQC2HuAC3iC3EqWI4FnpChAPaQjyqj74cigszpRA+7Z+Gg==";
const LEAF: &str = "MIIB1DCCAXugAwIBAgIBATAKBggqhkjOPQQDAjAvMS0wKwYDVQQDDCRTZXJ2ZXIgTGF1bmNoZXIgRGlzcG9zYWJsZSBUZXN0IFJvb3QwIBcNMjYxMjE1MDgwODI5WhgPMjA3NjAzMjcwODA4MjlaMB4xHDAaBgNVBAMME2NlcnRpZmljYXRlLmludmFsaWQwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAS06N0kybDbF/5Sw+rYYUAJ6nGZM4OhGNUZ3g4qtezmBaYN1Oyi8MjixEPnK3oLxyjPcq6GL5x610EP2OQLsEtCo4GWMIGTMAwGA1UdEwEB/wQCMAAwDgYDVR0PAQH/BAQDAgeAMBMGA1UdJQQMMAoGCCsGAQUFBwMBMB4GA1UdEQQXMBWCE2NlcnRpZmljYXRlLmludmFsaWQwHQYDVR0OBBYEFAINw48glcRiEm+qycgUUptCACq5MB8GA1UdIwQYMBaAFNJcE9aHyUmbRLKYDlb9QHtwFOm8MAoGCCqGSM49BAMCA0cAMEQCID7cH7tW9ewF0s0Z3mnAJmimmRE/JYF1KheYn98V0BEFAiB+VxNDCJ/D/o4Z/QEgVyo5tggSz9VNu5oIWtsywcbeJw==";
// Public, test-only material. Never use this synthetic key for a real server.
const TEST_KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgVPIHuvkkzJJ6cqJsQhP15q/V4vQPgW+OsbAWFXV4ehmhRANCAAS06N0kybDbF/5Sw+rYYUAJ6nGZM4OhGNUZ3g4qtezmBaYN1Oyi8MjixEPnK3oLxyjPcq6GL5x610EP2OQLsEtC";
const NAME: &str = "certificate.invalid";
const VALID_TIME: u64 = 2_000_000_000;

#[derive(Debug)]
struct Clock(u64);
impl TimeProvider for Clock {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(Duration::from_secs(self.0)))
    }
}

fn cert(encoded: &str) -> CertificateDer<'static> {
    STANDARD.decode(encoded).unwrap().into()
}

fn fingerprint() -> String {
    format!("{:x}", Sha256::digest(cert(LEAF).as_ref()))
}

fn tls(verifier: Arc<Verifier>, name: &str, clock: u64) -> Result<(), Error> {
    let now = Arc::new(Clock(clock));
    let mut client = ClientConfig::builder_with_details(verifier.provider.clone(), now.clone())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    client.resumption = rustls::client::Resumption::disabled();
    let server = ServerConfig::builder_with_details(verifier.provider.clone(), now)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![cert(LEAF)],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(STANDARD.decode(TEST_KEY).unwrap())),
        )?;
    let client = ClientConnection::new(
        Arc::new(client),
        ServerName::try_from(name.to_owned()).unwrap(),
    )?;
    let server = ServerConnection::new(Arc::new(server))?;
    let mut client = rustls::Connection::Client(client);
    let mut server = rustls::Connection::Server(server);
    fn deliver(from: &mut rustls::Connection, to: &mut rustls::Connection) -> Result<(), Error> {
        let mut flight = Vec::new();
        from.write_tls(&mut flight).unwrap();
        let mut flight = flight.as_slice();
        while !flight.is_empty() {
            assert_ne!(to.read_tls(&mut flight).unwrap(), 0);
            to.process_new_packets()?;
        }
        Ok(())
    }
    for _ in 0..10 {
        deliver(&mut client, &mut server)?;
        deliver(&mut server, &mut client)?;
        if !client.is_handshaking() && !server.is_handshaking() {
            return Ok(());
        }
    }
    panic!("fixture TLS did not complete");
}

#[derive(Default)]
struct Calls {
    pin: Option<String>,
    lookup: usize,
    ask: usize,
    save: usize,
    fail_lookup: bool,
    fail_save: bool,
}

#[derive(Clone, Default)]
struct TestPins(Arc<Mutex<Calls>>);

impl PinStore for TestPins {
    fn lookup(&self) -> io::Result<Option<String>> {
        let mut calls = self.0.lock().unwrap();
        calls.lookup += 1;
        if calls.fail_lookup {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(calls.pin.clone())
    }

    fn persist(&self, fingerprint: &str) -> io::Result<()> {
        let mut calls = self.0.lock().unwrap();
        calls.save += 1;
        if calls.fail_save {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        calls.pin = Some(fingerprint.into());
        Ok(())
    }
}

fn case(
    store: impl PinStore + 'static,
    trace: &TestPins,
    anchor: &str,
    choice: Choice,
) -> Arc<Verifier> {
    let trace = trace.clone();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert(anchor)).unwrap();
    let system = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .unwrap();
    Arc::new(Verifier::with_policy(
        store,
        Some(system),
        provider,
        move |_, shown| {
            assert_eq!(shown, fingerprint());
            trace.0.lock().unwrap().ask += 1;
            choice
        },
    ))
}

#[test]
fn once_cancel_and_drop_before_finish_do_not_store_a_pin() {
    for choice in [Choice::Once, Choice::Cancel, Choice::Always] {
        let pins = TestPins::default();
        // The leaf is not a trusted anchor for its own issuer.
        let verifier = case(pins.clone(), &pins, LEAF, choice);
        assert_eq!(
            tls(verifier.clone(), NAME, VALID_TIME).is_ok(),
            !matches!(choice, Choice::Cancel)
        );
        if !matches!(choice, Choice::Always) {
            verifier.finish().unwrap();
        }
        drop(verifier);
        let calls = pins.0.lock().unwrap();
        assert_eq!((calls.lookup, calls.ask, calls.save), (1, 1, 0));
        assert!(calls.pin.is_none());
    }
}

#[test]
fn always_only_publishes_at_finish_and_failure_is_returned() {
    for fail_save in [false, true] {
        let pins = TestPins::default();
        pins.0.lock().unwrap().fail_save = fail_save;
        let verifier = case(pins.clone(), &pins, LEAF, Choice::Always);
        tls(verifier.clone(), NAME, VALID_TIME).unwrap();
        assert!(pins.0.lock().unwrap().pin.is_none());
        assert_eq!(verifier.finish().is_err(), fail_save);
        let calls = pins.0.lock().unwrap();
        assert_eq!(calls.save, 1);
        assert_eq!(calls.pin, (!fail_save).then(fingerprint));
    }
}

#[test]
fn unreadable_and_mismatched_pins_reject_before_system_fallback() {
    for (fail_lookup, pin) in [(true, None), (false, Some("a".repeat(64)))] {
        let pins = TestPins::default();
        pins.0.lock().unwrap().fail_lookup = fail_lookup;
        pins.0.lock().unwrap().pin = pin;
        let verifier = case(pins.clone(), &pins, ROOT, Choice::Always);
        assert!(tls(verifier.clone(), NAME, VALID_TIME).is_err());
        assert!(verifier.failure().contains(if fail_lookup {
            "Could not read"
        } else {
            "changed"
        }));
        verifier.finish().unwrap();
        let calls = pins.0.lock().unwrap();
        assert_eq!((calls.lookup, calls.ask, calls.save), (1, 0, 0));
    }
}

#[test]
fn existing_pin_and_system_roots_keep_old_certificate_precedence() {
    let pins = TestPins::default();
    let verifier = case(pins.clone(), &pins, ROOT, Choice::Always);
    tls(verifier.clone(), NAME, VALID_TIME).unwrap();
    verifier.finish().unwrap();
    assert!(tls(verifier, "other.invalid", VALID_TIME).is_err());
    {
        let mut calls = pins.0.lock().unwrap();
        assert_eq!((calls.ask, calls.save), (0, 0));
        calls.pin = Some(fingerprint());
        calls.lookup = 0;
    }
    let verifier = case(pins.clone(), &pins, ROOT, Choice::Cancel);
    tls(verifier.clone(), "other.invalid", VALID_TIME).unwrap();
    assert_eq!(pins.0.lock().unwrap().lookup, 1);
    assert!(tls(verifier.clone(), NAME, 7_000_000_000).is_err());
    assert!(verifier.failure().contains("expired"));
    let calls = pins.0.lock().unwrap();
    assert_eq!((calls.lookup, calls.ask, calls.save), (1, 0, 0));
}

#[test]
fn legacy_pin_reopens_after_always_and_cannot_clobber_an_existing_pin() {
    let dir = tempfile::tempdir().unwrap();
    let host = serde_json::from_str(
        r#"{"id":"fixture","name":"Fixture","host":"certificate.invalid","rdp":{"enabled":true}}"#,
    )
    .unwrap();
    let path = dir.path().join("servers.json");
    let trace = TestPins::default();
    let verifier = case(
        LegacyPinStore::new(&path, &host),
        &trace,
        LEAF,
        Choice::Always,
    );
    tls(verifier.clone(), NAME, VALID_TIME).unwrap();
    let reopened = LegacyPinStore::new(&path, &host);
    assert!(reopened.lookup().unwrap().is_none());
    verifier.finish().unwrap();
    assert_eq!(reopened.lookup().unwrap(), Some(fingerprint()));
    let second = case(
        LegacyPinStore::new(&path, &host),
        &trace,
        LEAF,
        Choice::Cancel,
    );
    tls(second.clone(), NAME, VALID_TIME).unwrap();
    second.finish().unwrap();
    reopened.persist(&fingerprint()).unwrap();
    assert!(reopened.persist(&"c".repeat(64)).is_err());
    assert_eq!(reopened.lookup().unwrap(), Some(fingerprint()));
    assert_eq!(trace.0.lock().unwrap().ask, 1);
}

#[cfg(target_os = "linux")]
#[test]
fn ordinary_legacy_pin_survives_shared_rdp_gate_without_credential_io() {
    use std::{io::Read, os::unix::net::UnixStream};
    use x509_cert::der::Decode as _;

    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server = ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert(LEAF)],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(STANDARD.decode(TEST_KEY).unwrap())),
        )
        .unwrap();
    let server = Arc::new(server);
    let fixture = tempfile::tempdir().unwrap();
    let host: SshRemoteHost = serde_json::from_str(
        r#"{"id":"desktop","name":"Fixture","host":"certificate.invalid","rdp":{"enabled":true}}"#,
    )
    .unwrap();
    let config = fixture.path().join("servers.json");
    for saved in [fingerprint(), "a".repeat(64)] {
        let store = LegacyPinStore::new(&config, &host);
        store.persist(&saved).unwrap();
        let peer = server.clone();
        let (client, mut remote) = UnixStream::pair().unwrap();
        for socket in [&client, &remote] {
            socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
        }
        let thread = std::thread::spawn(move || {
            let mut server = ServerConnection::new(peer).unwrap();
            while server.is_handshaking() {
                if server.complete_io(&mut remote).is_err() {
                    return false;
                }
            }
            // The ordinary gate only provides a TLS stream and channel
            // binding; this fixture does not send any CredSSP frame.
            server.reader().read(&mut [0u8; 1]).is_err()
        });
        let verifier = Arc::new(Verifier::with_policy(store, None, provider.clone(), |_, _| {
            panic!("an existing pin must not require approval")
        }));
        let result = crate::remote_desktop::rdp::tls::connect(
            client,
            ServerName::try_from(NAME.to_owned()).unwrap(),
            provider.clone(),
            verifier,
        );
        if saved == fingerprint() {
            let (verified_tls, binding) = result.unwrap();
            let leaf = cert(LEAF);
            let decoded = x509_cert::Certificate::from_der(leaf.as_ref()).unwrap();
            assert_eq!(binding, decoded.tbs_certificate.subject_public_key_info.subject_public_key.as_bytes().unwrap());
            drop(verified_tls);
            assert!(thread.join().unwrap());
        } else {
            assert!(result.is_err());
            assert!(!thread.join().unwrap());
        }
        let store = LegacyPinStore::new(&config, &host);
        assert_eq!(store.lookup().unwrap(), Some(saved));
        remove_saved_pin(&store.0).unwrap();
    }
}
