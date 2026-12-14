# Configuration and backup formats

## Active configuration

The Linux launcher prefers `$XDG_CONFIG_HOME/server-launcher/servers.json` or `~/.config/server-launcher/servers.json`. The Windows launcher prefers `%LOCALAPPDATA%\Server Launcher\servers.json`. Existing legacy search paths are retained. This JSON is **not encrypted**. In particular, environment variables, HTTP headers, command text, and scripts may contain secrets. Saved SSH/RDP/VNC credentials continue using existing OS-backed bindings when available. Keep this file and older backups private.

The typed JSON keeps opaque fields on the configuration root, server records, and global Remote Desktop settings. A record's extensions travel with that record, not with an unrelated replacement. Preservation of unknown fields inside every other nested type is not yet guaranteed. The legacy importer validates recognized records before merging. It does not silently convert an unreadable current configuration into defaults on save.

## Portable encrypted backup v1

Data & Backup can create a new `.slbackup` file and inspect an authenticated backup without applying it. Export refuses to overwrite a file and reopens/verifies the saved data. Bring the backup passphrase when you move the file. The app does not issue an export recovery key; a lost passphrase means the backup cannot be opened.

- The file starts with four bytes `SLV1`, followed by a four-byte big-endian JSON header length (maximum 8 KiB), the canonical header, a 16-byte authentication tag, then the XChaCha20-Poly1305 body and its tag. Body plaintext is limited to 64 MiB.
- The header contains the passphrase key mode, Argon2id parameters and salt, wrapped data key, optional recovery slot for the underlying format, and body/header nonces. The body version is authenticated. A separate tag binds the full header without requiring payload re-encryption to change a key slot.
- Decoded body v1 is a JSON object with `backup_version`, `config` and `credentials`. The credentials map is keyed by SSH host ID and stores SSH/RDP/VNC secrets inside the ciphertext. Machine-specific OS credential references are not transferred. Missing or contradictory bindings are rejected. Plain preview shows only counts, not secret values.
- Creation writes a private staging file, syncs and authenticates it, then persists it without clobbering the destination. On Unix the staging file is owner-only; Windows permissions follow its containing directory. Put the backup in a directory you control.

Primary format choices: [Argon2id RFC 9106](https://www.rfc-editor.org/rfc/rfc9106.html) and [RustCrypto XChaCha20-Poly1305](https://docs.rs/chacha20poly1305/). Portable exports remain password-protected and never probe the OS key store. The library also supports an explicit OS-protected key slot for a trusted local vault, and an explicit encrypted rollback snapshot before replacing a payload. These are backend primitives, not active settings migration, app lock, automatic rotation, or user-facing encrypted restore. An older reader will reject the local OS mode.
