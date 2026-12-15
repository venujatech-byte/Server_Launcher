//! Complete and durably authorize the RDP TLS transport before CredSSP.
use super::{error, Verifier};
use rustls::{
    crypto::CryptoProvider, pki_types::ServerName, ClientConfig, ClientConnection, StreamOwned,
};
use std::{
    io::{self, Read, Write},
    sync::Arc,
};
use x509_cert::der::Decode;

pub(in crate::remote_desktop) fn connect<S: Read + Write>(
    socket: S,
    server_name: ServerName<'static>,
    provider: Arc<CryptoProvider>,
    verifier: Arc<Verifier>,
) -> io::Result<(StreamOwned<ClientConnection, S>, Vec<u8>)> {
    let mut tls_config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| error("Could not configure RDP TLS."))?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    tls_config.resumption = rustls::client::Resumption::disabled();

    let tls_client = ClientConnection::new(Arc::new(tls_config), server_name)
        .map_err(|_| error("Could not start RDP TLS."))?;
    let mut tls_stream = StreamOwned::new(tls_client, socket);
    while tls_stream.conn.is_handshaking() {
        tls_stream
            .conn
            .complete_io(&mut tls_stream.sock)
            .map_err(|_| error(verifier.failure()))?;
    }
    verifier.finish()?;
    let cert = tls_stream
        .conn
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or_else(|| error("The RDP host did not send a certificate."))?;
    let cert = x509_cert::Certificate::from_der(cert.as_ref())
        .map_err(|_| error("The RDP host sent an invalid certificate."))?;
    let binding = cert
        .tbs_certificate
        .subject_public_key_info
        .subject_public_key
        .as_bytes()
        .ok_or_else(|| error("The RDP server key could not be read."))?
        .to_owned();
    Ok((tls_stream, binding))
}
