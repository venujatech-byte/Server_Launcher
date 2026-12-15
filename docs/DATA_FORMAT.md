# Configuration and backup formats

## Active settings

Legacy profiles use `servers.json`: Linux prefers `$XDG_CONFIG_HOME/server-launcher/` or `~/.config/server-launcher/`; Windows prefers `%LOCALAPPDATA%\Server Launcher`. Legacy search paths remain available to unprotected profiles. JSON is **not encrypted**. Commands, scripts, environment values, headers and extensions may carry secrets even when saved SSH/RDP/VNC passwords use the OS store.

An **already protected Linux profile** uses `.launcher-vault/settings.slvault`. Unlock and restore require a healthy, authenticated destination. A failed unlock never falls back to JSON. The guarded first-protection transaction creates an independent, password-encrypted copy of the exact original bytes at `.launcher-vault/before-protection.slarchive`. It deliberately retains the original plaintext file. Protect it and any earlier copies separately. Exporting a backup does not enable protection.

The typed model preserves unknown fields on the root, individual servers and global Remote Desktop settings. Protected admission refuses unsupported saved login credentials and known lossy conversions. Unprotected profiles retain their existing JSON import and export tools; these do not provide encrypted rollback.

## Portable encrypted backup v1

In **Settings → Data & Backup**, choose **Export encrypted backup** and set a separate passphrase. An export never overwrites an existing file and reopens the result for verification. A protected export includes the last saved generation, not pending edits. A legacy export can retrieve saved logins from the OS store. No export recovery key is issued: keep the backup passphrase.

- An `SLV1` envelope starts with four magic bytes, a four-byte big-endian header length (maximum 8 KiB), the canonical JSON header, a 16-byte authentication tag, and the XChaCha20-Poly1305 ciphertext and tag. Body plaintext is limited to 64 MiB.
- The authenticated header carries key mode, key wrapping and nonces. Password mode uses [Argon2id](https://www.rfc-editor.org/rfc/rfc9106.html); [XChaCha20-Poly1305](https://docs.rs/chacha20poly1305/) protects the wrapped data key and body. Changing a password slot does not re-encrypt the payload or update old archives.
- A portable v1 body contains `backup_version`, `config` and a `credentials` map keyed by SSH host ID. Missing or inconsistent bindings are rejected. OS credential references are not portable. Unix exports are private; Windows permissions depend on the destination directory.

## Restore into a protected Linux profile

1. Exit the launcher. On reopening, enter the current vault password and choose **Restore backup** instead of **Unlock**. No server starts during review.
2. Select a private, single-link file you own (mode `0600`). **Open encrypted file** accepts a supported `.slbackup` or `.slvault` with its own password. **Open migration archive** uses the original protection password for `.slarchive`. **Show automatic backups** lists verified copies from this same profile; no older password is needed for that list.
3. Choose **Merge new servers** to append only absent server keys and keep all existing records and settings. **Replace all settings** replaces the whole configuration. Review counts, including skipped records, and explicitly approve any commands set to start after unlock. Unsupported formats or saved login credentials cannot be restored.
4. Confirm the operation. The launcher rechecks the selected and active generations and verifies an encrypted `.launcher-vault/pre-restore-*.slvault` rollback before replacing settings. Close and reopen, then unlock again. If the result is uncertain, keep the rollback and reopen before making further changes.

The first save after unlock and eligible saves at least five minutes apart attempt to preserve the **previous** settings under `.launcher-vault/automatic-backups/`. Successful rotation keeps the ten most recent managed copies. Manual exports, migration archives and rollbacks are not pruned. Failed verification may leave extra copies or no new backup. Check the status in Data & Backup; a successful settings save alone does not prove a new backup exists.
