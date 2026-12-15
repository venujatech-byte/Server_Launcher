//! Same TLS/CredSSP gate as the ordinary connector, with a disposable Unix
//! stream only. The post-verification marker contains no credentials.
use super::wire::ClientPins;
use crate::{
    config::SshRemoteHost,
    remote_desktop::{
        rdp::{
            pin_binding::{self, Route},
            tls,
        },
        trust::{
            fixture_key::{LEAF, TEST_KEY},
            Choice, Verifier,
        },
    },
};
use base64::{engine::general_purpose::STANDARD, Engine};
use rustls::{
    pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName},
    ServerConfig, ServerConnection, StreamOwned,
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    os::unix::net::{UnixDatagram, UnixStream},
    sync::Arc,
    time::Duration,
};

const CONTINUATION: &[u8; 14] = b"lab-can-follow";

pub(crate) fn expected_pin() -> String {
    format!(
        "{:x}",
        Sha256::digest(STANDARD.decode(LEAF).expect("valid fixture certificate"))
    )
}

pub(super) fn attempt(host: &SshRemoteHost, broker: UnixDatagram) -> io::Result<bool> {
    let scope = pin_binding::endpoint(host, Route::Direct).map_err(io::Error::other)?;
    let address = ServerName::try_from(host.host.clone()).map_err(io::Error::other)?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server = ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(
            vec![STANDARD.decode(LEAF).map_err(io::Error::other)?.into()],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(
                STANDARD.decode(TEST_KEY).map_err(io::Error::other)?,
            )),
        )
        .map_err(io::Error::other)?;
    let (child, fixture) = UnixStream::pair()?;
    for socket in [&child, &fixture] {
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    }
    let peer = std::thread::spawn(move || -> io::Result<bool> {
        let mut fixture = StreamOwned::new(
            ServerConnection::new(Arc::new(server)).map_err(io::Error::other)?,
            fixture,
        );
        let mut marker = [0u8; CONTINUATION.len()];
        match fixture.read_exact(&mut marker) {
            Ok(()) if &marker == CONTINUATION => Ok(true),
            Ok(()) => Err(io::Error::other("Wrong synthetic continuation.")),
            Err(_) => Ok(false),
        }
    });
    let expected = expected_pin();
    let pins = ClientPins::new(broker, scope);
    let receipt = pins.receipt();
    let verifier = Arc::new(Verifier::with_policy(
        pins,
        None,
        provider.clone(),
        move |_, digest| {
            // This merely requests Always; the real parent owns approval and
            // must return a durable acknowledgment before any continuation.
            if digest == expected {
                Choice::Always
            } else {
                Choice::Cancel
            }
        },
    ));
    let sent = match tls::connect(child, address, provider, verifier) {
        Ok((mut verified, binding)) if !binding.is_empty() => verified
            .write_all(CONTINUATION)
            .and_then(|_| verified.flush())
            .is_ok(),
        Ok(_) => return Err(io::Error::other("Missing synthetic TLS channel binding.")),
        Err(_) => false,
    };
    let received = peer
        .join()
        .map_err(|_| io::Error::other("Synthetic TLS peer failed."))??;
    match (sent, received, receipt()) {
        (true, true, Some(true)) => Ok(true),
        (false, false, Some(false)) => Ok(false),
        _ => Err(io::Error::other(
            "Synthetic continuation or its authenticated verdict was not confirmed.",
        )),
    }
}
