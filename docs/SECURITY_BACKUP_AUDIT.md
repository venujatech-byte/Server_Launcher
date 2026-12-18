# Security and backup compatibility audit

Reviewed `materaudit` at `1ba7a3c` on 2026-12-17.

The findings below describe the audited revision. The follow-up changes are listed at the end.

**Release recommendation — Hold migration for existing remote profiles.** The launcher can export encrypted backups with saved logins, but the available restore workflow rejects those logins. A successful export or preview does not establish that the user can recover the profile.

## Scope and branch changes

This review focused on Linux first-time protection, legacy JSON compatibility, credential handling, and backup recovery. The branch also changes shared Linux and Windows code, Docker, SSH, RDP, ADB, sensors, and Settings. Those areas did not receive a full regression audit.

| Comparison base | Commits | Files changed | Lines added | Lines removed | Net lines |
|---|---:|---:|---:|---:|---:|
| main at `79f1a612` | 859 | 1,000 | 139,989 | 181,659 | −41,670 |
| chore/docker-audit at `b53c2e9` | 336 | 828 | 108,024 | 182,468 | −74,444 |

The second comparison includes 539 new files, 87 deletions, 124 modifications, and 78 renames. Counts include tests, documentation, lockfiles, and other tracked files. The comparisons overlap and should not be added together.

Reproduce the counts with each base substituted for `BASE`.

```sh
git rev-list --count BASE..1ba7a3c
git diff --shortstat BASE...1ba7a3c
git diff --name-status BASE...1ba7a3c | cut -c1 | sort | uniq -c
```

## Why the existing profile cannot enable protection

The inspected Linux profile had a private settings file (0600), but its directory was 0755. Enrollment requires 0700. It also contained SSH hosts, saved credential references, ADB devices, Docker sudo preferences, remote desktop profiles, and an existing RDP trust directory. These create multiple independent blockers. No missing or duplicate IDs were found in the checked server, host, device, script, or command lists.

Changing directory permissions alone cannot make this profile eligible. **Keep the original JSON, saved credentials, and trust records intact.** Removing them to pass enrollment could prevent access to existing connections.

## Findings

### 1. Critical — Encrypted exports can be impossible to restore

[Backup capture](../shared/storage/backup.rs#L69) collects SSH, RDP, and VNC secrets from the profile or OS credential store. [Legacy backup preview](../shared/ui_kit/backup.rs#L118) reports counts without applying the backup. The [protected restore path](../shared/storage/protected_restore.rs#L158) passes the backup through [active profile validation](../shared/storage/active_payload.rs#L83), which rejects nonempty login secrets before either merge or replacement.

Provide a reviewed restore path that securely rebinds credentials on the destination. Until then, disclose the restore limitation before export and during preview.

### 2. High — First-time protection excludes established remote profiles

[First-use eligibility](../shared/storage/backup.rs#L276) rejects SSH hosts, ADB devices, Docker sudo hosts, remote package history, host-linked commands or scripts, and automatic startup. [Credential checks](../shared/storage/admission.rs#L127) also reject saved login fields. The [Linux setup flow](../server_launcher_rust/src/app/first_protection.rs#L150) checks for legacy RDP trust and desktop autostart entries. The [profile directory check](../shared/vault/profile.rs#L69) enforces ownership and permissions.

Show all blockers before restart. Offer explicit, verified permission repair where appropriate. Preserve trust and credential bindings during migration and retain a verified rollback copy. Keep the existing safety checks until migration supports these records.

### 3. High — Legacy JSON export depends on the original machine

[JSON export](../shared/storage/server_dialogs.rs#L31) saves the active configuration first, clears SSH passwords, and removes extension fields. It can retain OS credential references. [Import](../shared/storage/merge.rs#L20) may attempt to resolve those references on a different machine and fail. A settings save failure also prevents export.

Explain which records are excluded. Allow a reviewed import with missing logins marked for re-entry, preserving any existing usable credentials. Never put plaintext login passwords into a readable export.

### 4. High — A successful JSON merge can omit settings

[Merge logic](../shared/storage/merge.rs#L64) handles servers, hosts, devices, scripts, commands, and selected preferences. It omits Docker sudo preferences, package download history, global remote desktop settings, and log settings. The export also drops unknown fields at the root, server, and remote desktop levels.

Show a preview of skipped sections and distinguish a partial merge from full recovery. Require explicit review before applying privileged preferences or startup commands.

### 5. High — Older JSON can load differently across entry points

[Manual import](../shared/config.rs#L492) accepts several shapes, including arrays and server dictionaries. [Startup](../shared/config.rs#L445) deserializes directly into ConfigFile. [Vault admission](../shared/storage/admission.rs#L127) additionally requires explicit servers and ssh_hosts arrays. Even a local profile without SSH hosts can fail if the latter field is absent.

A startup parse failure records a [load error](../shared/storage/startup.rs#L12). This blocks [legacy writes](../shared/app_storage.rs#L72), including import and the save preceding JSON export. It also blocks [encrypted export](../shared/storage/backup.rs#L127). This is a possible explanation for several operations failing together. The exact failure seen in the desktop app was not reproduced.

Offer read-only recovery and a reviewed conversion into a new file. Preserve the source and reject ambiguous or lossy conversions.

### 6. Medium — Recovery options depend on profile mode and platform

[Data & Backup](../shared/ui_kit/settings/data_backup.rs) exposes automatic encrypted snapshots only for protected Linux profiles. Protected recovery runs at startup. Legacy mode offers encrypted preview and readable JSON merge. Windows lacks the Linux first-use setup. See the [data format and restore guide](DATA_FORMAT.md).

Show the current mode, available recovery paths, and restrictions directly in Settings.

### 7. High — Deleted Linux profiles can reappear from legacy files

When the per-user `servers.json` is absent and the launcher starts in legacy mode, it searches for `servers.json` in the working directory, its parent, the user's home directory, and the executable's directory, in that order. The normal per-user path is `$XDG_CONFIG_HOME/server-launcher/servers.json` when an absolute `XDG_CONFIG_HOME` is set, or `~/.config/server-launcher/servers.json` otherwise. [Linux config path](../shared/config.rs#L373) · [Legacy fallback](../shared/config.rs#L416)

After the user deleted the per-user file, a read-only check found copies in the home directory and repository root. Each contained five SSH host records and two keyring references. Neither contained inline SSH passwords. A fallback file can bring the host records back, and its references can still resolve to passwords in the Linux keyring. The keyring entries and live authentication were not checked. [SSH credential lookup](../shared/ssh_credentials.rs#L92) · [Linux credential store](../shared/credential_store.rs#L88)

Show which file startup loaded. Provide an explicit reset that prevents automatic re-import and gives the user a separate choice about deleting the app's saved keyring credentials.

## Verification required before release

- [ ] Test older local JSON with omitted optional fields, server dictionaries, and arrays. Verify malformed input leaves the original unchanged.
- [ ] Exercise permission review, cancellation, and recovery with an existing RDP trust directory and remote profiles.
- [ ] Export and restore an encrypted profile with SSH, RDP, and VNC credentials on the same machine and a clean second machine.
- [ ] Compare every supported settings section after merge and replacement. Report intentional omissions and confirm privileged changes.
- [ ] Verify wrong passwords, unavailable credential stores, interrupted writes, and failed restores preserve the active profile and rollback copy.
- [ ] Verify automatic snapshot rotation and restoration after restart. Check that platform-specific controls accurately describe availability.
- [ ] Test startup with the primary profile missing and a legacy copy in each fallback location. Verify that an explicit reset starts with an empty profile and handles keyring entries according to the user's choice.

## Evidence limits

This was a source review with read-only local profile checks. No passwords, host addresses, or command contents are included. Compilation was interrupted. Live migration, import, export, and restore were not exercised. The findings identify code paths and compatibility restrictions, not a confirmed runtime diagnosis for every reported failure.

## Follow-up changes

| Finding | Change | Remaining limit |
|---|---|---|
| Encrypted backup recovery | Unprotected profiles can authenticate, review, and merge encrypted backups. The merge stores saved logins through the system credential store. | Protected startup still requires a backup without saved logins. |
| First-time protection | Security shows the password-protection state and offers legacy migration. The active vault supports verified host-bound keyring references, SSH password transport, direct and tunneled RDP/VNC owner grants, and matching legacy RDP trust pins. | Unresolved or unsupported references, gateway RDP, unsupported trust and automatic startup remain gated. Live remote authentication and migration verification are pending. |
| Legacy JSON portability | New exports omit saved login references and write only the selected output file. | Older exports can still contain OS-specific references. |
| Partial merge | Review dialogs now identify global settings and history that the merge leaves in place. | Legacy merges still cover records and selected preferences. |
| Older JSON at startup | Settings loading accepts historical launcher arrays with valid typed records. | Server dictionaries and external formats still go through manual review. Protected enrollment continues to check for losses. |
| Historical profile fallback | Linux leaves copies in historical locations alone when the per-user file is missing. Use **Import legacy JSON** to recover a copy explicitly. | Existing keyring entries are managed separately. |
| File selection and confirmation | Linux uses GTK file and confirmation dialogs. The previous confirmation backend needed `zenity`, which was absent on the affected machine. | A GTK chooser accepted a disposable JSON path in GNOME. The full launcher flow still needs a live check. |
