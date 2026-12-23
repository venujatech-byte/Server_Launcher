# Server Launcher release audit

Reviewed `materaudit` at `4aac486` on 2026-12-20. The diff from the merge base with local `origin/main` (`79f1a61`) covers 1,005 files, 143,137 additions and 182,068 deletions. These are branch totals including docs and generated files, not a measure of manual review coverage.

**Recommendation — address command-file privacy, privileged password lifetime and history loss before release.** The findings below come from source tracing and compilation. Priority reflects user impact. No incident, credential disclosure or lost production data was observed.

## High priority

### 1. External commands leave readable scripts behind on Linux

[Saved commands](../../shared/app/commands.rs#L355) pass the full command to the [Linux launcher](../../server_launcher_rust/src/commands.rs#L736). It writes the text twice in a temporary script, requests mode 0755 and returns after spawning. There is no cleanup in that path. Private command arguments can remain readable after closing a terminal when the temporary directory is shared. An encrypted profile does not cover those copies.

Avoid the script where possible. Otherwise keep it in an owner-only directory, restrict access from creation and arrange cleanup on both failure and completion. Review the [existing temporary file library's lifetime rules](https://docs.rs/tempfile/latest/tempfile/struct.NamedTempFile.html). Check normal exit, delayed terminal startup and failed launch with synthetic data.

### 2. Docker sudo authorization outlives the documented cache period

[Security guidance](../SECURITY.md#L17) says five minutes. The [general cache](../../shared/sudo_cache.rs#L9) enforces this, but [Docker](../../shared/docker/page/mod.rs#L146) looks up a separate, untimed map populated by the [prompt](../../shared/docker/page/dialog_sudo.rs#L54). The [secret](../../shared/docker/transport/sudo.rs#L17) uses zeroizing storage, which helps when dropped. Hiding the app keeps the map alive. Subsequent jobs can reuse a password long after the user expects another prompt.

Keep per-target reuse within the documented interval. Expire idle entries, include cached engine handles in the review, and leave already authorized jobs undisturbed. Check two tasks inside the interval, one after expiry, host changes and tray restore.

### 3. An initial history read failure disables saving for the session

[History opening](../../shared/docker/jobs/history.rs#L101) can fail during directory creation or JSON reading. [Queue initialization](../../shared/docker/jobs/queue.rs#L63) records an error without a history object. Retry returns immediately when that object is absent. [New jobs](../../shared/docker/jobs/queue.rs#L278) remain visible in memory but cannot be saved, even if access returns. This is distinct from temporary writer lock contention.

Retain the path, retry transient errors and reconcile session jobs by existing history keys. Preserve malformed originals and provide explicit recovery. Verify that both previous and new records survive restart after a temporary read failure.

## Medium priority

### 4. Windows misses the retry after a blocked history write

[Windows startup](../../server_launcher_windows/src/app/startup.rs#L328) uses the shared queue. Only the [Linux frame loop](../../server_launcher_rust/src/app/runtime.rs#L43) calls retry. [Pending changes](../../shared/docker/jobs/history.rs#L155) survive contention in memory but may disappear if no further write occurs before exit. Use a common retry hook and check that the final job persists after a competing writer releases the lock without another job starting.

### 5. History writes can stall the UI

[Job tracking](../../shared/docker/jobs/queue.rs#L278) and [clearing](../../shared/docker/jobs/queue.rs#L158) call the writer synchronously. [Retry](../../shared/docker/jobs/history.rs#L145) uses a nonblocking mutex attempt but still reads, serializes and syncs the file on the caller once acquired. Latency was not measured. Move disk work off the frame loop and provide a bounded shutdown drain. Check responsiveness with slow storage and pending writes.

### 6. Docker output sits outside the settings vault

[Startup](../../shared/docker/page/mod.rs#L130) selects docker-jobs.json. [Capture](../../shared/docker/jobs/history.rs#L25) applies [redaction](../../shared/docker/jobs/output.rs#L77) before JSON persistence. This is a real safeguard, but the final pass receives no per-job secret list. Upstream masking varies by operation. Build text, host details and other sensitive output may remain readable to someone with file access. This is a retention risk, not proof of password leakage.

Document the boundary in Jobs, offer metadata-only retention and verify with synthetic values across build, failure, restart and clear. Follow [OWASP logging guidance](https://cheatsheetseries.owasp.org/cheatsheets/Logging_Cheat_Sheet.html#data-to-exclude) on excluding sensitive values.

### 7. Profile review sets a deadline that is never checked

[First protection](../../server_launcher_rust/src/app/first_protection.rs#L331) initializes a five-minute expiry. Neither display nor submission reads it. Focus loss clears the password, and [confirmation](../../shared/vault/profile_migration.rs#L173) rechecks the source. Those safeguards do not expire the review. Enforce the deadline before submission and refresh the review. Check expiry with the window continuously focused.

### 8. A stalled file chooser can freeze the launcher

[Linux chooser](../../shared/file_picker.rs#L43) spawns a thread then joins it synchronously. [Backup UI](../../shared/ui_kit/backup.rs#L110) calls it during rendering. GTK fallback handles returned errors but cannot run while the portal is still waiting. Return results asynchronously, preserve cancellation and verify main-window repaint, chooser dismissal and unavailable portal behavior.

### 9. Inactive SSH command timeout changes when hidden

[Settings](../../shared/ui_kit/settings/startup.rs#L56) offers inactivity rules. [Linux](../../server_launcher_rust/src/app/runtime.rs#L179) and [Windows](../../server_launcher_windows/src/app/runtime.rs#L157) clear the inactivity timer when hidden. This preserves background tasks by design but resets elapsed time and is invisible in the preference. Explain the exception or make it explicit when hiding. Check ordinary minimize, tray hide and restore separately.

### 10. External terminal failures can look successful

The [commands UI](../../shared/app/commands.rs#L355) discards local and SSH launch errors. The [ADB helper](../../shared/adb/terminal_contacts.rs#L35) and [Linux command helper](../../server_launcher_rust/src/commands.rs#L758) also ignore script write and permission failures. Stop on preparation failure and show a sanitized error. Check unavailable terminal and unwritable temporary storage.

## Lower priority

### 11. Native Wayland can promise a tray action it cannot perform

[Dialog](../../shared/modals/close_confirmation.rs#L118) uses icon availability for its label. [Tray code](../../shared/app/tray.rs#L76) minimizes on native Wayland even with an icon. Use the same capability check for label and action. Verify native Wayland and XWayland separately.

### 12. Backup documentation contradicts the replacement path

[Security documentation](../SECURITY.md#L15) says protected restore refuses saved logins. [Replace](../../shared/storage/protected_restore.rs#L194) passes the portable backup into [vault encoding](../../shared/storage/cold_startup.rs#L478), which handles SSH, RDP and VNC secrets. Merge imports server definitions only. The migration archive can still need original credential-store entries. [Migration](../../server_launcher_rust/src/app/first_protection.rs#L424) explicitly retains readable legacy JSON. Document these as distinct recovery paths. Verify each in disposable profiles before promising portability or recommending deletion of originals.

## Verification and remaining scope

Linux compilation passed with 17 binary and 22 test-target warnings, including duplicates. Test targets compiled for checking only. The unused review deadline is one of those warnings.

```sh
PKG_CONFIG_PATH=/tmp/sl-audit-native/sysroot/usr/lib64/pkgconfig cargo check --offline --locked -j 4 --manifest-path server_launcher_rust/Cargo.toml --all-targets
```

This was a risk-based review of the Rust launchers and shared workflows. It included the updater's [size and digest check](../../shared/updater.rs#L387). Independent release signing remains a documented follow-up. No native Windows compiler check, dependency advisory scan, live authentication, restore, GUI, network, installer or performance tests were run. Legacy Python, full Android web UI, platform collectors, packaging and every third-party dependency were outside detailed review. No user profile or live server was changed.
