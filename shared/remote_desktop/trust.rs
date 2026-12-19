use super::vnc::Connection;
use crate::config::SshRemoteHost;
use rustls::{
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        WebPkiServerVerifier,
    },
    crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider},
    pki_types::{CertificateDer, ServerName, UnixTime},
    CertificateError, DigitallySignedStruct, Error, SignatureScheme,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
use x509_cert::der::Decode;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Once,
    Always,
    Replace,
    Cancel,
}

pub(crate) struct Prompt {
    pub subject: String,
    pub fingerprint: String,
    pub answer: mpsc::Sender<Choice>,
    pub vault_review: Option<VaultPrompt>,
}

#[derive(Clone)]
pub(crate) struct VaultPrompt {
    pub endpoint: String,
    pub current_fingerprint: Option<String>,
}

pub(crate) struct SavedPin {
    pub name: String,
    pub fingerprint: String,
    pub path: PathBuf,
}

pub(crate) fn saved_pins(config_path: &Path, hosts: &[SshRemoteHost]) -> io::Result<Vec<SavedPin>> {
    let directory = config_path.with_file_name("rdp-trust");
    if !entry_exists(&directory, true)? {
        return Ok(Vec::new());
    }
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut pins = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file()
            || entry
                .path()
                .extension()
                .is_none_or(|extension| extension != "sha256")
        {
            continue;
        }
        let path = entry.path();
        let name = hosts
            .iter()
            .find(|host| pin_path(config_path, host) == path)
            .map_or_else(
                || "Unmatched or changed host".to_owned(),
                |host| host.name.clone(),
            );
        let fingerprint = read_pin(&path)
            .map(|value| value.unwrap_or_else(|| "Fingerprint missing".to_owned()))
            .unwrap_or_else(|_| "Invalid fingerprint file".to_owned());
        pins.push(SavedPin {
            name,
            fingerprint,
            path,
        });
    }
    pins.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(pins)
}

pub(crate) fn remove_saved_pin(path: &Path) -> io::Result<()> {
    if !entry_exists(store_path(path)?, true)? {
        return Err(io::ErrorKind::NotFound.into());
    }
    fs::remove_file(path)
}

/// Transfer only pins whose saved host still names the exact endpoint and
/// whose route has an equivalent protected trust authority.
#[cfg(target_os = "linux")]
pub(crate) fn migration_pins(
    config_path: &Path,
    hosts: &[SshRemoteHost],
) -> io::Result<std::collections::BTreeMap<String, String>> {
    use std::os::{fd::AsRawFd, unix::fs::{MetadataExt, OpenOptionsExt}};

    let path = config_path.with_file_name("rdp-trust");
    let directory = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(&path)
    {
        Ok(directory) => directory,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(error) => return Err(error),
    };
    let initial = directory.metadata()?;
    // SAFETY: geteuid has no arguments and does not retain memory.
    let uid = unsafe { libc::geteuid() };
    let invalid = || io::Error::other("Legacy RDP trust contains an unverified pin or unsupported endpoint.");
    if initial.uid() != uid || initial.mode() & 0o022 != 0 {
        return Err(invalid());
    }
    // Use the held directory throughout enumeration and opens, even if its
    // original name is exchanged while the review is reading pins.
    let held = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
    let mut pins = std::collections::BTreeMap::new();
    for entry in fs::read_dir(held)? {
        let entry = entry?;
        let name = entry.file_name();
        let host = hosts.iter()
            .find(|host| pin_path(config_path, host).file_name() == Some(name.as_os_str()))
            .ok_or_else(invalid)?;
        let scope = if let Some(scope) = super::rdp::pin_binding::legacy_tunnel(host) {
            scope
        } else {
            super::session::protected_direct::scope(host)?
        };
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(entry.path())?;
        let metadata = file.metadata()?;
        regular_entry(&metadata, false)?;
        if metadata.uid() != uid || metadata.mode() & 0o022 != 0 || metadata.nlink() != 1 {
            return Err(invalid());
        }
        let fingerprint = read_fingerprint(&file)?;
        let after = file.metadata()?;
        if after.len() != metadata.len()
            || after.ctime() != metadata.ctime()
            || after.ctime_nsec() != metadata.ctime_nsec()
            || pins.insert(scope, fingerprint).is_some()
        {
            return Err(invalid());
        }
    }
    let current = fs::symlink_metadata(&path)?;
    if !current.is_dir()
        || current.dev() != initial.dev()
        || current.ino() != initial.ino()
        || current.ctime() != initial.ctime()
        || current.ctime_nsec() != initial.ctime_nsec()
    {
        return Err(invalid());
    }
    Ok(pins)
}

/// Pin I/O for an already selected endpoint. Only a missing pin permits
/// the usual TLS policy; an unavailable store must not look like no pin.
pub(crate) trait PinStore: Send + Sync {
    fn lookup(&self) -> io::Result<Option<String>>;
    fn persist(&self, fingerprint: &str) -> io::Result<()>;
    fn stage_review(&self, _: &str) -> io::Result<()> { Err(io::ErrorKind::Unsupported.into()) }
    fn cancel_review(&self) {}
}

pub(crate) struct LegacyPinStore(PathBuf);

impl LegacyPinStore {
    pub(crate) fn new(config_path: &Path, host: &SshRemoteHost) -> Self {
        Self(pin_path(config_path, host))
    }
}

impl PinStore for LegacyPinStore {
    fn lookup(&self) -> io::Result<Option<String>> {
        read_pin(&self.0)
    }

    fn persist(&self, fingerprint: &str) -> io::Result<()> {
        let directory = store_path(&self.0)?;
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(directory)?;
        if !entry_exists(directory, true)? {
            return Err(io::ErrorKind::NotFound.into());
        }
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        writeln!(file, "{fingerprint}")?;
        file.as_file().sync_all()?;
        match file.persist_noclobber(&self.0) {
            Ok(_) => Ok(()),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists
                && self.lookup()?.as_deref() == Some(fingerprint) => Ok(()),
            Err(_) => Err(io::Error::other("Could not save this RDP certificate. A different certificate may already be trusted.")),
        }
    }
}

pub(crate) struct Verifier {
    system: Option<Arc<WebPkiServerVerifier>>,
    provider: Arc<CryptoProvider>,
    pins: Box<dyn PinStore>,
    accepted: Mutex<Option<String>>,
    permanent: Mutex<Option<String>>,
    failure: Mutex<Option<&'static str>>,
    ask: Box<dyn Fn(String, String) -> Choice + Send + Sync>,
    vault_candidate: Option<VaultCandidate>,
}

struct VaultCandidate {
    pending: Mutex<Option<(String, String)>>,
    consent: Choice,
}

impl std::fmt::Debug for Verifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RdpCertificateVerifier")
            .finish_non_exhaustive()
    }
}

impl Verifier {
    pub(crate) fn new(
        pins: impl PinStore + 'static,
        provider: Arc<CryptoProvider>,
        state: Arc<Mutex<Connection>>,
        ctx: egui::Context,
    ) -> Self {
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        let system = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
            .build()
            .ok();
        Self::with_policy(pins, system, provider, Self::viewer_prompt(state, ctx, None))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn with_vault_review(
        pins: impl PinStore + 'static,
        provider: Arc<CryptoProvider>,
        state: Arc<Mutex<Connection>>,
        ctx: egui::Context,
        review: VaultPrompt,
    ) -> Self {
        let consent = if review.current_fingerprint.is_some() { Choice::Replace } else { Choice::Always };
        let mut verifier = Self::with_policy(pins, None, provider, Self::viewer_prompt(state, ctx, Some(review)));
        verifier.vault_candidate = Some(VaultCandidate { pending: Mutex::new(None), consent });
        verifier
    }

    fn viewer_prompt(state: Arc<Mutex<Connection>>, ctx: egui::Context, vault_review: Option<VaultPrompt>) -> impl Fn(String, String) -> Choice + Send + Sync {
        move |subject, fingerprint| {
            let (answer, reply) = mpsc::channel();
            state.lock().unwrap().trust_prompt = Some(Prompt { subject, fingerprint, answer, vault_review: vault_review.clone() });
            ctx.request_repaint();
            let choice = reply.recv_timeout(Duration::from_secs(90)).unwrap_or(Choice::Cancel);
            state.lock().unwrap().trust_prompt = None;
            ctx.request_repaint();
            choice
        }
    }

    pub(super) fn with_policy(
        pins: impl PinStore + 'static,
        system: Option<Arc<WebPkiServerVerifier>>,
        provider: Arc<CryptoProvider>,
        ask: impl Fn(String, String) -> Choice + Send + Sync + 'static,
    ) -> Self {
        Self {
            system,
            provider,
            pins: Box::new(pins),
            accepted: Mutex::new(None),
            permanent: Mutex::new(None),
            failure: Mutex::new(None),
            ask: Box::new(ask),
            vault_candidate: None,
        }
    }

    pub(crate) fn failure(&self) -> &'static str {
        self.failure
            .lock()
            .unwrap()
            .unwrap_or("RDP TLS verification failed. Check the host name and certificate.")
    }

    pub(crate) fn finish(&self) -> io::Result<()> {
        if self.needs_vault_review() {
            return Err(io::Error::other("A protected certificate review needs a completed TLS proof."));
        }
        let fingerprint = self.permanent.lock().unwrap().take();
        if let Some(fingerprint) = fingerprint {
            self.pins.persist(&fingerprint)?;
        }
        Ok(())
    }

    pub(super) fn needs_vault_review(&self) -> bool {
        self.vault_candidate.as_ref().is_some_and(|review| review.pending.lock().unwrap().is_some())
    }

    // Called only for the leaf of the completed, signature-verified TLS handshake.
    pub(super) fn finish_vault_review(&self, verified_peer_der: &[u8]) -> io::Result<()> {
        let unavailable = || io::Error::other("The protected RDP certificate review is not available.");
        let review = self.vault_candidate.as_ref().ok_or_else(unavailable)?;
        let (subject, fingerprint) = review.pending.lock().map_err(|_| unavailable())?.take()
            .ok_or_else(unavailable)?;
        if fingerprint != format!("{:x}", Sha256::digest(verified_peer_der)) {
            return Err(io::Error::other("The protected RDP certificate changed during verification."));
        }
        self.pins.stage_review(&fingerprint)?;
        if (self.ask)(subject, fingerprint.clone()) != review.consent {
            self.pins.cancel_review();
            return Err(io::Error::other("The protected RDP certificate was not saved."));
        }
        self.pins.persist(&fingerprint)
    }

    fn reject(&self, message: &'static str) -> Error {
        *self.failure.lock().unwrap() = Some(message);
        Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)
    }
}

fn pin_path(path: &Path, host: &SshRemoteHost) -> PathBuf {
    let mut digest = Sha256::new();
    for value in [&host.id, &host.host] {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    }
    if let Some(profile) = &host.rdp {
        digest.update(profile.port.to_le_bytes());
        digest.update([u8::from(profile.tunnel_via_ssh)]);
        if profile.tunnel_via_ssh {
            digest.update(crate::ssh_credentials::binding(host));
        }
    }
    path.with_file_name("rdp-trust")
        .join(format!("{:x}.sha256", digest.finalize()))
}

fn store_path(path: &Path) -> io::Result<&Path> {
    path.parent().ok_or_else(|| io::Error::other("Invalid certificate store path."))
}

// Missing is different from malformed. Never follow a link as a new trust decision.
fn regular_entry(metadata: &fs::Metadata, directory: bool) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("Unexpected RDP certificate store link."));
        }
    }
    if (directory && metadata.is_dir()) || (!directory && metadata.is_file()) {
        Ok(())
    } else {
        Err(io::Error::other("Unexpected RDP certificate store entry."))
    }
}

fn entry_exists(path: &Path, directory: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => regular_entry(&metadata, directory).map(|_| true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn read_pin(path: &Path) -> io::Result<Option<String>> {
    if !entry_exists(store_path(path)?, true)? || !entry_exists(path, false)? {
        return Ok(None);
    }
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.read(true).open(path)?;
    regular_entry(&file.metadata()?, false)?;
    read_fingerprint(&file).map(Some)
}

fn read_fingerprint(file: &fs::File) -> io::Result<String> {
    use std::io::Read;
    let mut value = String::new();
    file.take(67).read_to_string(&mut value)?;
    let value = value.strip_suffix("\r\n").or_else(|| value.strip_suffix('\n')).unwrap_or(&value);
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(io::Error::other("Invalid RDP certificate fingerprint."));
    }
    Ok(value.to_ascii_lowercase())
}

#[cfg(any(test, all(target_os = "linux", feature = "protected-startup-lab", debug_assertions)))]
#[path = "trust_fixture_key.rs"]
pub(super) mod fixture_key;

#[cfg(test)]
#[path = "trust_certificate_fixtures.rs"]
pub(crate) mod certificate_fixtures;

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let cert = x509_cert::Certificate::from_der(certificate.as_ref())
            .map_err(|_| Error::InvalidCertificate(CertificateError::BadEncoding))?;
        let validity = cert.tbs_certificate.validity;
        if !(validity.not_before.to_unix_duration().as_secs()
            ..=validity.not_after.to_unix_duration().as_secs())
            .contains(&now.as_secs())
        {
            return Err(self.reject("The RDP certificate is expired or not yet valid."));
        }
        let fingerprint = format!("{:x}", Sha256::digest(certificate.as_ref()));
        if let Some(saved) = self.pins.lookup()
            .map_err(|_| self.reject("Could not read the saved RDP certificate fingerprint."))?
        {
            if saved == fingerprint {
                return Ok(ServerCertVerified::assertion());
            }
            if self.vault_candidate.is_none() {
                return Err(self.reject("The RDP certificate changed. Verify the new fingerprint with the server administrator before changing trust."));
            }
        }
        if let Some(candidate) = &self.vault_candidate {
            let mut saved = candidate.pending.lock().unwrap();
            if saved.as_ref().is_some_and(|(_, pin)| pin != &fingerprint) {
                return Err(self.reject("The protected RDP certificate changed during verification."));
            }
            // Permit only the rest of the TLS proof here, not a login or
            // persistence. Rustls still verifies the peer signature.
            *saved = Some((cert.tbs_certificate.subject.to_string().chars().take(512).collect(), fingerprint));
            return Ok(ServerCertVerified::assertion());
        }
        if let Some(system) = &self.system {
            match system.verify_server_cert(certificate, intermediates, name, ocsp, now) {
                Ok(valid) => return Ok(valid),
                Err(Error::InvalidCertificate(CertificateError::UnknownIssuer)) => {}
                Err(error) => return Err(error),
            }
        }
        if self.accepted.lock().unwrap().as_deref() == Some(&fingerprint) {
            return Ok(ServerCertVerified::assertion());
        }
        match (self.ask)(
            cert.tbs_certificate.subject.to_string(),
            fingerprint.clone(),
        ) {
            Choice::Cancel | Choice::Replace => return Err(self.reject("The RDP certificate was not trusted.")),
            Choice::Always => *self.permanent.lock().unwrap() = Some(fingerprint.clone()),
            Choice::Once => {}
        }
        *self.accepted.lock().unwrap() = Some(fingerprint);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(
            message,
            cert,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_removes_saved_certificate_pins() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("servers.json");
        let host: SshRemoteHost = serde_json::from_str(
            r#"{"id":"test","name":"Test host","host":"example.test","rdp":{"enabled":true}}"#,
        )
        .unwrap();
        let path = pin_path(&config_path, &host);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("{}\n", "a".repeat(64))).unwrap();

        let pins = saved_pins(&config_path, std::slice::from_ref(&host)).unwrap();
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].name, "Test host");
        assert_eq!(pins[0].fingerprint, "a".repeat(64));
        remove_saved_pin(&pins[0].path).unwrap();
        assert!(saved_pins(&config_path, &[host]).unwrap().is_empty());
    }

    #[test]
    fn treats_a_corrupt_pin_as_an_error_and_normalizes_the_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pin");
        assert!(read_pin(&path).unwrap().is_none());
        fs::write(&path, "junk").unwrap();
        assert!(read_pin(&path).is_err());
        for ending in ["", "\n", "\r\n"] {
            fs::write(&path, format!("{}{ending}", "A".repeat(64))).unwrap();
            assert_eq!(read_pin(&path).unwrap().unwrap(), "a".repeat(64));
        }
        for ending in [" ", "\n\n", "\r\n ", "\n  trailing"] {
            fs::write(&path, format!("{}{ending}", "A".repeat(64))).unwrap();
            assert!(read_pin(&path).is_err());
        }
        assert!(read_pin(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_linked_pins_and_directories() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let pin = dir.path().join("pin");
        fs::write(&pin, "a".repeat(64)).unwrap();
        let link = dir.path().join("link");
        symlink(&pin, &link).unwrap();
        assert!(read_pin(&link).is_err());
        let store = dir.path().join("rdp-trust");
        symlink(dir.path(), &store).unwrap();
        assert!(read_pin(&store.join("pin")).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn migration_matches_exact_direct_host_and_rejects_unmatched_or_linked_pins() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("servers.json");
        let mut host: SshRemoteHost = serde_json::from_str(
            r#"{"id":"test","name":"Test host","host":"example.test","rdp":{"enabled":true}}"#,
        ).unwrap();
        let pin = pin_path(&config, &host);
        let scope = super::super::session::protected_direct::scope(&host).unwrap();
        let fingerprint = "a".repeat(64);
        fs::create_dir_all(pin.parent().unwrap()).unwrap();
        fs::write(&pin, &fingerprint).unwrap();
        assert_eq!(
            migration_pins(&config, std::slice::from_ref(&host)).unwrap(),
            [(scope, fingerprint)].into(),
        );
        let original = host.host.clone();
        host.host = "different.test".into();
        assert!(migration_pins(&config, std::slice::from_ref(&host)).is_err());
        host.host = original;
        let outside = dir.path().join("outside");
        fs::rename(&pin, &outside).unwrap();
        symlink(&outside, &pin).unwrap();
        assert!(migration_pins(&config, &[host]).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn migration_preserves_tunnel_pin_without_claiming_a_specific_listener() {
        use crate::remote_desktop::rdp::pin_binding::{self, Route};
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("servers.json");
        let host: SshRemoteHost = serde_json::from_str(
            r#"{"id":"test","name":"Test","host":"example.test","rdp":{"enabled":true,"tunnel_via_ssh":true}}"#,
        ).unwrap();
        let pin = pin_path(&config, &host);
        fs::create_dir_all(pin.parent().unwrap()).unwrap();
        let fingerprint = "a".repeat(64);
        fs::write(pin, &fingerprint).unwrap();
        let legacy = pin_binding::legacy_tunnel(&host).unwrap();
        assert_ne!(legacy, pin_binding::endpoint(&host, Route::Ssh("127.0.0.1:3389".parse().unwrap())).unwrap());
        assert_eq!(migration_pins(&config, &[host]).unwrap(), [(legacy, fingerprint)].into());
    }
}
