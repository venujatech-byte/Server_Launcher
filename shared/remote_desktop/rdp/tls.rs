//! Complete and durably authorize the RDP TLS transport before CredSSP.
use super::{error, Verifier};
use ironrdp::connector::{ClientConnector, Config};
use ironrdp_blocking::{Framed, Upgraded};
use rustls::{
    crypto::CryptoProvider, pki_types::ServerName, ClientConfig, ClientConnection, StreamOwned,
};
use std::{
    io::{self, Read, Write},
    sync::Arc,
};
use x509_cert::der::Decode;

pub(super) fn negotiate<S: Read + Write + Sync>(
    mut framed: Framed<S>,
    connector: &mut ClientConnector,
    server_name: ServerName<'static>,
    verifier: impl FnOnce(Arc<CryptoProvider>) -> io::Result<Arc<Verifier>>,
    require_login_authority: impl FnOnce(&mut Config) -> io::Result<()>,
) -> io::Result<(Upgraded, Framed<StreamOwned<ClientConnection, S>>, Vec<u8>)> {
    let upgrade = ironrdp_blocking::connect_begin(&mut framed, connector).map_err(|_| {
        error("RDP security negotiation failed. Check the server's NLA and TLS settings.")
    })?;
    let (socket, unprocessed) = framed.into_inner();
    if !unprocessed.is_empty() {
        return Err(error(
            "The RDP server sent unexpected data before the TLS handshake.",
        ));
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = verifier(provider.clone())?;
    let (stream, binding) = connect(socket, server_name, provider, verifier)?;
    require_login_authority(&mut connector.config)?;
    Ok((
        ironrdp_blocking::mark_as_upgraded(upgrade, connector),
        Framed::new(stream),
        binding,
    ))
}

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
    if !verifier.needs_vault_review() { verifier.finish()?; }
    let cert = tls_stream
        .conn
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or_else(|| error("The RDP host did not send a certificate."))?;
    if verifier.needs_vault_review() { verifier.finish_vault_review(cert.as_ref())?; }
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
