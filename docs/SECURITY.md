# Security and verification boundaries

- Verify a new or changed SSH fingerprint independently before trusting it. Docker operations that require a previously verified key fail without it. Explicit first-use fingerprint enrollment and the remaining password-delivery paths still need work.
- Do not expose an unauthenticated Docker API. Docker over SSH uses the selected engine, and opening a local preview does not imply that a service should be published to the network. On a standard installation, Docker group membership gives root-level control of that host.
- Linux and Windows use OS-backed storage for saved SSH credentials when available. Old plaintext configuration backups remain outside the migration. Protect them and don't put credentials in issue reports, benchmark data, or patches.
- Local script askpass now creates a private directory and files with owner-only permissions. The password is treated as data, not inserted into shell source. Cleanup on cancellation, spawn failure, and exit remains best effort. A hard crash can leave a private temporary file. Remote script sudo credential transport is a separate, still-open issue.
- GitHub Actions are pinned to upstream commits. Only the publishing job requests a write token. Asset digests verify downloaded bytes; a separately trusted release signature remains an open improvement.

The [audit](AUDIT.md) distinguishes source review, compilation, and live verification. Compile checks alone do not guarantee safe onboarding or runtime behavior.
