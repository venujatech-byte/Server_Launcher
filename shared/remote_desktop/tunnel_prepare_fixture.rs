//! Check the production command and local descriptor without launching SSH.
use super::{PreparedTunnel, SshRemoteHost, Tunnel};
use std::{
    io::Read,
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_millis(250);

fn host() -> SshRemoteHost {
    serde_json::from_str(
        r#"{"id":"fixture","name":"Fixture","host":"  ssh.example.invalid  ",
            "user":"  developer  ","port":2222,"key_path":"  /fixture key  ",
            "use_agent":false,"strict_host_key":true,"credential_ref":"not-a-real-ref"}"#,
    )
    .unwrap()
}

fn prepare(
    password: Option<&str>,
    available: impl FnOnce() -> bool,
) -> std::io::Result<PreparedTunnel> {
    Tunnel::prepare(
        &host(),
        "::1".parse().unwrap(),
        3389,
        TIMEOUT,
        password,
        available,
    )
}

const EXPECTED_TUNNEL_ARGS: &[&str] = &[
    "-o",
    "StrictHostKeyChecking=yes",
    "-o",
    "IdentityAgent=none",
    "-o",
    "ConnectTimeout=5",
    "-o",
    "ExitOnForwardFailure=yes",
    "-o",
    "ServerAliveInterval=15",
    "-o",
    "ServerAliveCountMax=2",
    "-o",
    "ControlPath=none",
    "-o",
    "ForkAfterAuthentication=no",
    "-o",
    "ClearAllForwardings=yes",
    "-o",
    "PermitLocalCommand=no",
    "-o",
    "ForwardAgent=no",
    "-x",
    "-T",
    "-p",
    "2222",
    "-i",
    "/fixture key",
    "-W",
    "[::1]:3389",
    "--",
    "developer@ssh.example.invalid",
];

#[test]
fn prepared_resolved_secret_uses_only_a_private_password_descriptor() {
    let sample = "synthetic tunnel password";
    let prepared = prepare(Some(sample), || true).unwrap();
    let mut reader = prepared.password_reader.unwrap();
    let fd = reader.as_raw_fd();
    // The parent fd must never be inheritable until this child's pre-exec.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);
    assert_eq!(prepared.command.get_program(), "sshpass");
    let args: Vec<_> = prepared
        .command
        .get_args()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(&args[..3], ["-d", &fd.to_string(), "ssh"]);
    assert_eq!(&args[3..], EXPECTED_TUNNEL_ARGS);
    assert_eq!(prepared.command.get_envs().count(), 0);
    // Unix kernels may round configured timeouts to a scheduler tick.
    let (reference, _peer) = UnixStream::pair().unwrap();
    reference.set_read_timeout(Some(TIMEOUT)).unwrap();
    reference.set_write_timeout(Some(TIMEOUT)).unwrap();
    assert_eq!(
        prepared.stream.read_timeout().unwrap(),
        reference.read_timeout().unwrap()
    );
    assert_eq!(
        prepared.stream.write_timeout().unwrap(),
        reference.write_timeout().unwrap()
    );
    reader.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut sent = zeroize::Zeroizing::new(String::new());
    reader.read_to_string(&mut sent).unwrap();
    assert_eq!(*sent, format!("{sample}\n"));
}

#[test]
fn prepared_key_agent_mode_never_uses_legacy_refs_or_sshpass() {
    let prepared = prepare(None, || panic!("key or agent mode does not need sshpass")).unwrap();
    assert!(prepared.password_reader.is_none());
    assert_eq!(prepared.command.get_program(), "ssh");
    let args: Vec<_> = prepared
        .command
        .get_args()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(&args[..2], ["-o", "BatchMode=yes"]);
    assert_eq!(&args[2..], EXPECTED_TUNNEL_ARGS);
    assert_eq!(prepared.command.get_envs().count(), 0);

    let mut agent = host();
    agent.key_path.clear();
    agent.use_agent = true;
    agent.strict_host_key = false;
    let prepared = Tunnel::prepare(&agent, "::1".parse().unwrap(), 3389, TIMEOUT, None, || {
        panic!("agent mode does not need sshpass")
    })
    .unwrap();
    let args: Vec<_> = prepared
        .command
        .get_args()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(
        &args[..4],
        [
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=accept-new"
        ]
    );
    assert!(!args.contains(&"IdentityAgent=none") && !args.contains(&"-i"));
    assert!(prepared.password_reader.is_none());
}

#[test]
fn prepared_secret_preserves_helper_missing_and_invalid_line_errors() {
    let reason = |result: std::io::Result<PreparedTunnel>| result.err().unwrap().to_string();
    assert_eq!(
        reason(prepare(Some("synthetic"), || false)),
        "Install sshpass to use the saved SSH password for this tunnel."
    );
    for secret in [
        "dummy\nline",
        "dummy\rline",
        "dummy\0nul",
        &"a".repeat(4097),
    ] {
        assert_eq!(
            reason(prepare(Some(secret), || true)),
            "The saved SSH password cannot be passed to sshpass."
        );
    }
}
