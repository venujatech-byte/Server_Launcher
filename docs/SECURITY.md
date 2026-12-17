# Security and verification boundaries

- Verify a new or changed SSH fingerprint independently before trusting it. Docker operations that require a previously verified key fail without it. Explicit first-use fingerprint enrollment and the remaining password-delivery paths still need work.
- Do not expose an unauthenticated Docker API. Docker over SSH uses the selected engine, and opening a local preview does not imply that a service should be published to the network. On a standard installation, Docker group membership gives root-level control of that host.
- Linux and Windows use OS-backed storage for saved SSH credentials when available. Old plaintext configuration backups remain outside the migration. Protect them and don't put credentials in issue reports, benchmark data, or patches.
- Local script askpass now creates a private directory and files with owner-only permissions. The password is treated as data, not inserted into shell source. Cleanup on cancellation, spawn failure, and exit remains best effort. A hard crash can leave a private temporary file. Remote script sudo credential transport is a separate, still-open issue.
- GitHub Actions are pinned to upstream commits. Only the publishing job requests a write token. Asset digests verify downloaded bytes; a separately trusted release signature remains an open improvement.

The [audit](AUDIT.md) distinguishes source review, compilation, and live verification. Compile checks alone do not guarantee safe onboarding or runtime behavior.

## Encrypted backup boundaries

A portable `.slbackup` protects a copy, not existing JSON or older backups. Argon2id (64 MiB, three iterations, four lanes) derives a passphrase key. RustCrypto XChaCha20-Poly1305 authenticates the wrapped data key, header and payload. Fresh nonces separate writes. Passphrase fields expose masks to egui history; failed backup password attempts use a bounded retry delay.

Protected Linux restore requires a fresh unlock and explicit confirmation before replacing settings. It refuses saved SSH/RDP/VNC login data; it never writes those credentials into legacy JSON. First protection retains the original plaintext source. Changing the vault password does not revoke passwords on existing backups. See [data format and restore steps](DATA_FORMAT.md).

Windows uses current-user DPAPI directly with the existing host entropy and stored representation. Native compatibility remains unverified. Do not infer protected-profile or automatic-backup support on Windows. Encryption at rest cannot defend an unlocked process against a privileged local attacker. Remembered local sudo credentials expire after five minutes. Never share raw settings, credentials, clipboard contents or typed input in diagnostics.

**F-211 (Linux process memory):** at process entry, request `PR_SET_DUMPABLE=0` before loading credentials. A denied request is reported to stderr. This live process setting does not encrypt memory or apply to unrelated child executables, and may restrict attaching a debugger to the launcher. Native behavior was not tested in this audit.
