# Security and verification boundaries

- Verify a new or changed SSH fingerprint independently before trusting it. Docker operations that require a previously verified key fail without it. Explicit first-use fingerprint enrollment and the remaining password-delivery paths still need work.
- Do not expose an unauthenticated Docker API. Docker over SSH uses the selected engine, and opening a local preview does not imply that a service should be published to the network. On a standard installation, Docker group membership gives root-level control of that host.
- Linux and Windows use OS-backed storage for saved SSH credentials when available. Old plaintext configuration backups remain outside the migration. Protect them and don't put credentials in issue reports, benchmark data, or patches.
- Local script askpass now creates a private directory and files with owner-only permissions. The password is treated as data, not inserted into shell source. Cleanup on cancellation, spawn failure, and exit remains best effort. A hard crash can leave a private temporary file. Remote script sudo credential transport is a separate, still-open issue.
- GitHub Actions are pinned to upstream commits. Only the publishing job requests a write token. Asset digests verify downloaded bytes; a separately trusted release signature remains an open improvement.

The [audit](AUDIT.md) distinguishes source review, compilation, and live verification. Compile checks alone do not guarantee safe onboarding or runtime behavior.

## Encrypted backup boundaries

The new portable `.slbackup` format encrypts a copy, not the active JSON or older backups. Argon2id (64 MiB, three iterations, four lanes) derives a passphrase key; RustCrypto XChaCha20-Poly1305 wraps a random data key and authenticates the header and payload. Fresh nonces separate writes. Passphrase fields expose masks to egui's text history, and remembered sudo credentials now expire after five minutes. Do not reuse a real password in a diagnostic fixture or share raw settings, clipboard contents, or typed input.

Windows now calls current-user DPAPI directly, with the same legacy host entropy and stored representation. Native conversion and compatibility still need confirmation. A live encrypted store needs an authenticated, non-plaintext handoff to the independent viewer and SSH credential helpers before migration can be enabled. Never restore authenticated credentials by writing them back to an ordinary JSON file. The [data format](DATA_FORMAT.md) documents what is actually implemented and what is not. This protects backups at rest; it does not protect an unlocked process from a privileged local attacker.

**F-211 (Linux process memory):** at process entry, request `PR_SET_DUMPABLE=0` before loading credentials. A denied request is reported to stderr. This live process setting does not encrypt memory or apply to unrelated child executables, and may restrict attaching a debugger to the launcher. Native behavior was not tested in this audit.
