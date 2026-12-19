# Configuration and backup formats

## Active settings

Legacy profiles use `servers.json`. On Linux the default directory is `$XDG_CONFIG_HOME/server-launcher/` or `~/.config/server-launcher/`. If the per-user file is missing, use **Settings → Data & Backup → Import legacy JSON** to bring back a historical copy. Startup leaves those copies alone. Windows prefers `%LOCALAPPDATA%\Server Launcher` and retains the historical search paths. JSON is readable. Commands, scripts, environment values, headers and extensions may carry secrets even when saved SSH/RDP/VNC passwords use the OS store.

Closing the main window can keep Server Launcher running in the system tray, with active terminals, SSH sessions and other owned tasks preserved. Use **Exit Server Launcher** in the tray menu to quit the process, or **Lock and close** in Security to end an encrypted session. A minimized protected session remains unlocked.

A **protected Linux profile** uses `.launcher-vault/settings.slvault`. Unlock and restore require a healthy, authenticated destination. A failed unlock never falls back to JSON. Exporting a backup does not enable protection.

On Linux, open **Settings → Security**. Use **Choose older settings file** to review and import a historical JSON file when needed. This uses the legacy merge described below, so check the preview for its scope. If the active profile folder uses older permissions, **Make profile folder private** can set its mode to `0700` after approval. The active `servers.json` must be a single-link regular file with mode `0600`.

Save changes and finish running tasks, then choose **Migrate legacy JSON to vault**. The launcher checks the exact saved settings and restarts to a separate review if it can migrate safely. Exit other Server Launcher instances from their tray menus and close desktop viewer windows before reviewing. If the profile is busy, exit the other instances and select **Retry review**. Typed legacy server arrays and local settings with an omitted empty `ssh_hosts` list are supported.

The migration supports SSH keys, agents and verified saved SSH passwords, direct and SSH-tunneled RDP and VNC profiles, ADB records, Docker sudo preferences, package history, and host-linked commands and scripts. Verified saved passwords are copied into the authenticated encrypted vault body, together with their host bindings. Existing OS entries remain available for rollback and historical archives. Older protected profiles upgrade their saved references to encrypted password values on the first successful unlock. Viewer processes request credentials from the unlocked owner for their selected connection. SSH passwords require `sshpass` on Linux. Verified legacy RDP trust records move into the vault, including those for SSH tunnels.

Migration refuses unresolved credential references, inline passwords that have not been moved into the system credential store, unsupported trust records and remote routes (including RDP gateways), and automatic startup. Keep the existing profile intact if eligibility fails. First-time setup is available on Linux.

Review the counts after restart, enter a new password twice, and confirm encryption. Nothing is published before confirmation. You then need a fresh password entry in the normal unlock window. The transaction creates an independently encrypted copy of the exact original at `.launcher-vault/before-protection.slarchive`. Both encrypted files initially use the same password but have independent encryption keys. Changing the vault password does not change the original archive password. The original plaintext file and any earlier copies remain on disk; protect them separately. Logs and unrelated files are not encrypted by setup.

An interrupted setup can leave `.launcher-vault.preparing`. The launcher preserves that evidence and blocks a plaintext fallback; it does not erase the stage or tell you that protection succeeded. Keep the original and have the profile checked before continuing.

The typed model preserves unknown fields on the root, individual servers and global Remote Desktop settings. Protected admission refuses unsupported saved login credentials and known lossy conversions. Unprotected profiles retain their existing JSON import and export tools; these do not provide encrypted rollback.

In Security settings, startup can require the master password, a four-digit PIN, or automatically unlock through the Linux credential store. A separate viewing PIN can be configured regardless of the startup mode. PIN verification uses an OS-held random key and a persistent retry delay. Access to the unlocked Linux account is part of the trust boundary. Saved connection passwords can be revealed temporarily after PIN verification.

## Portable encrypted backup v1

In **Settings → Data & Backup**, choose **Export encrypted backup** and set a separate passphrase. An export never overwrites an existing file and reopens the result for verification. A protected export includes the last saved generation, not pending edits. A legacy export can retrieve saved logins from the OS store. No export recovery key is issued: keep the backup passphrase.

- An `SLV1` envelope starts with four magic bytes, a four-byte big-endian header length (maximum 8 KiB), the canonical JSON header, a 16-byte authentication tag, and the XChaCha20-Poly1305 ciphertext and tag. Body plaintext is limited to 64 MiB.
- The authenticated header carries key mode, key wrapping and nonces. Password mode uses [Argon2id](https://www.rfc-editor.org/rfc/rfc9106.html); [XChaCha20-Poly1305](https://docs.rs/chacha20poly1305/) protects the wrapped data key and body. Changing a password slot does not re-encrypt the payload or update old archives.
- A portable v1 body contains `backup_version`, `config` and a `credentials` map keyed by SSH host ID. Missing or inconsistent bindings are rejected. OS credential references are not portable. Unix exports are private; Windows permissions depend on the destination directory.

## Restore into a protected Linux profile

1. Exit the launcher. On reopening, enter the current vault password and choose **Restore backup** instead of **Unlock**. No server starts during review.
2. Select a private, single-link file you own (mode `0600`). **Open encrypted file** accepts a supported `.slbackup` or `.slvault` with its own password. **Open migration archive** uses the original protection password for `.slarchive`. **Show automatic backups** lists verified copies from this same profile; no older password is needed for that list.
3. Choose **Merge new servers** to append only absent server keys and keep all existing records and settings. **Replace all settings** replaces the whole configuration. Review counts, including skipped records, and explicitly approve any commands set to start after unlock. Same-machine encrypted snapshots and migration archives can preserve verified system credential references. Portable files can restore encrypted login secrets directly into the protected profile.
4. Confirm the operation. The launcher rechecks the selected and active generations and verifies an encrypted `.launcher-vault/pre-restore-*.slvault` rollback before replacing settings. Close and reopen, then unlock again. If the result is uncertain, keep the rollback and reopen before making further changes.

The first save after unlock and eligible saves at least five minutes apart attempt to preserve the **previous** settings under `.launcher-vault/automatic-backups/`. Successful rotation keeps the ten most recent managed copies. Manual exports, migration archives and rollbacks are not pruned. Failed verification may leave extra copies or no new backup. Check the status in Data & Backup. A successful settings save alone does not prove a new backup exists.

## Merge into an unprotected profile

Choose **Settings → Data & Backup → Review a backup** and enter the passphrase for a `.slbackup` file. Review the record counts before approving the merge. Matching IDs update existing records. Saved SSH, RDP, and VNC logins are rebound to the system credential store. The merge uses the same settings scope as legacy JSON import, so Docker sudo preferences, package history, global Remote Desktop settings, and log settings stay as they were. Use **Import legacy JSON** if you reviewed a readable JSON file and want to apply it.
