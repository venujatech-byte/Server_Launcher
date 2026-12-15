# Server Launcher depth audit

Base: `b53c2e9dce8b10a1e8399f052e87ac5c9a34d355` (local rollback tag: `pre-depthaudit-cleanup`).

## Phase 0: baseline

Physical Rust lines include tests, comments and blanks. The non-test estimate uses a separate measure.

| Area | Files | Rust lines |
| --- | ---: | ---: |
| server_launcher_rust | 98 | 95,302 |
| server_launcher_windows | 99 | 107,478 |
| shared | 210 | 35,880 |
| Total | 407 | 238,660 |

Non-test baseline for this checkpoint: 209,913 lines (syntax-tree estimate; excludes test files and annotated test items; counts whitespace and comments).

### Shared Docker folders

| Folder | Files | Rust lines |
| --- | ---: | ---: |
| (root) | 3 | 641 |
| builds | 12 | 1,784 |
| compose | 21 | 2,794 |
| containers | 35 | 5,243 |
| context_upload | 5 | 721 |
| dockerize | 26 | 4,389 |
| images | 23 | 2,494 |
| jobs | 19 | 3,489 |
| maintenance | 5 | 599 |
| networks | 11 | 1,257 |
| page | 18 | 3,031 |
| transport | 12 | 2,073 |
| ui_kit | 5 | 1,100 |
| volumes | 9 | 1,023 |

### Fifteen largest Rust files

- `server_launcher_windows/src/app.rs`: 8,515
- `server_launcher_windows/src/sensors.rs`: 8,197
- `server_launcher_rust/src/remote_desktop/probe.rs`: 7,413
- `server_launcher_windows/src/remote_desktop/probe.rs`: 7,317
- `server_launcher_rust/src/app.rs`: 6,706
- `server_launcher_rust/src/adb_view.rs`: 6,023
- `server_launcher_windows/src/modals.rs`: 5,708
- `server_launcher_rust/src/modals.rs`: 5,698
- `server_launcher_rust/src/sensors.rs`: 4,921
- `server_launcher_windows/src/adb_view.rs`: 4,354
- `server_launcher_rust/src/remote_desktop/setup/plan.rs`: 3,587
- `server_launcher_windows/src/remote_desktop/setup/plan.rs`: 3,587
- `server_launcher_windows/src/remote_desktop/viewer.rs`: 3,123
- `server_launcher_windows/src/adb.rs`: 3,074
- `server_launcher_rust/src/remote_desktop/viewer.rs`: 2,947

### Existing evidence

- `APP_AUDIT.md`, `AUDIT_FIX_ROADMAP.md`, `docs/audit/`: prior app findings; retain history and recheck disposition before replacing.
- `docs/docker/AUDIT.md`, `docs/docker/DOCKERIZE_AUDIT.md`: prior Docker and Dockerize findings; the baseline already contains the Caddy/npm routing fixes.
- Baseline Linux and Windows GNU Cargo checks and Clippy completed in the earlier audit; Clippy had existing warnings. Repeat on the new checkpoint.
- No live SSH/Docker baseline yet. Defer performance behavior changes and mark runtime claims unverified.

## Findings

| ID | Severity | Location | Fix / decision | Status |
| --- | --- | --- | --- | --- |
| F-101 | Low | `shared/docker/*` module roots | Replace sibling module roots with directory `mod.rs` without changing behavior. | Fixed |
| F-401 | Medium | `src/modals.rs` and server host form | Share exact duplicate UI bodies and preserve both layouts. | Fixed |
| F-402 | Medium | `remote_desktop/probe.rs` | Share identical probe helpers without changing commands or sequence. | Fixed |
| F-403 | Medium | `remote_desktop/rdp.rs` and `rdp_clipboard.rs` | Share exact common RDP helpers and keep platform-specific paths. | Included in backend checkpoint |
| F-404 | Medium | `remote_desktop/vnc.rs` | Share exact common VNC helpers and keep platform-specific paths. | Included in backend checkpoint |
| F-405 | Medium | `app/commands.rs`, `app/listeners.rs` | Share exact duplicate desktop command and listener helpers. | Deferred to keep UI sources untouched |
| F-406 | Medium | ADB backend (viewer excluded) | Share exact duplicate ADB helpers without changing native platform handlers. | Included in backend checkpoint |
| F-407 | Medium | `app/sensors/` | Share equivalent sensor UI while retaining Windows-only controls. | Deferred to keep UI sources untouched |
| F-212 | Medium | `shared/docker/page/connection.rs` | Clarify unverified key, changed key, sign-in, access, CLI and daemon errors without echoing remote diagnostics. | Deferred to keep UI sources untouched |
| F-213 | Low | `shared/docker/containers/row_menu.rs` | Explain disabled row actions rather than leaving controls without feedback. | Deferred to keep UI sources untouched |
| F-215 | Low | `shared/docker/mod.rs` | Import test-only helpers only within test scope. | Deferred to leave mixed Compose UI module untouched |
| F-216 | Low | `shared/docker/jobs/backend.rs` | Remove a private job submission passthrough. | Included in backend checkpoint |
| F-217 | Low | `shared/docker/containers/details.rs` | Use a single selection check for all detail tabs. | Deferred to keep UI sources untouched |
| F-218 | High | Windows `app.rs` systemd queue | Require previously verified SSH host keys and ignore project CWD for Docker daemon restart. | Deferred to keep UI sources untouched |
| F-219 | Medium | Windows `app.rs` systemd results | Report remote Docker restart results in Jobs and refresh the active engine. | Deferred to keep UI sources untouched |
| F-002 | Medium | `remote_desktop/setup/`, platform key maps | Share the installer implementation, script assets, and input mapping. | Fixed |
| F-003 | High | `.github/workflows/build-and-publish.yml` | Limit write permission to the release publishing job. | Fixed |
| F-005 | High | `shared/docker/transport/ssh_engine.rs` | Constrain noninteractive SSH sessions and preserve explicit forwarding behavior. | Fixed |
| F-008 | Medium | `.github/workflows/` | Pin third-party actions to verified upstream commits. | Fixed |
| F-110 | Medium | Remote-desktop profiles, editor and session helpers | Use shared implementations for identical platform code. | Fixed |
| F-310 | High | SSH control socket directory | Use owner-only access from creation. | Fixed |
| F-311–312 | High | SSH diagnostics and benchmark output | Redact SSH credential diagnostics and keep timing CSV separate from diagnostics. | Included in backend checkpoint |
| F-313–317 | High | Cargo dependency locks | Narrow security updates after workspace lock consolidation. | Included in backend checkpoint |

## Checkpoint 1

- Original Rust tree: 238,660 physical lines, 209,913 estimated non-test lines.
- Checkpoint Rust tree: 214,191 physical lines, 190,594 estimated non-test lines.
- Git Rust diff: 13,379 additions, 37,848 deletions; net reduction 24,469 physical lines.
- Estimated non-test reduction: 19,319 lines (9.20%). No user-visible feature removed.
- Workspace and lock consolidation is not part of this first checkpoint. It and further duplicate reductions are tracked for the next patch.
- Live SSH/Docker before/after measurements and desktop UI verification are not available. No SSH speed improvement is claimed.

## Checkpoint 2 scope: backend only

The next series starts from the delivered checkpoint 1 tree. Keep UI code and frontend assets untouched: no settings forms, panels, dialogs, theme, icons, labels, layouts or visual behavior changes. Exclude prior UI candidates from this series rather than reverting them in the user's checkout. Continue sharing backend, dependency, protocol, transport, and build logic. The 30% number remains a target; don't move UI code to make up the difference.

| ID | Scope | Status |
| --- | --- | --- |
| F-403 | RDP audio, gateway, display protocol and clipboard backend sharing | Verified in both editions; native not run |
| F-404 | VNC handshake, framebuffer and pixel decoder sharing | Verified in both editions; native not run |
| F-111B | Share only the identical package job queue and WinGet worker; leave installer rendering unchanged. | Checked on Linux and Windows GNU |
| F-311 | Redact SSH host credentials from Debug | Verified in both editions |
| F-312 | Separate SSH benchmark timing output from diagnostics | Bash syntax and both Cargo checks passed; live host not run |
| F-318 | Share SSH credential validation and policy flags | Verified in both editions |
| F-215 | Import Docker helpers only in tests that use them | Deferred to leave mixed Compose UI module untouched |
| F-216 | Remove a private Docker job submission wrapper | Checked on Linux and Windows GNU |
| F-102 | Directory root for the shared SSH transport | Checked on Linux and Windows GNU |
| F-120–121 | Preserve original frontend paths while consolidating Cargo workspace and log core | Checked on Linux and Windows GNU |
| F-313–317 | Narrow lockfile advisory updates | Checked on Linux and Windows GNU |
| F-410 | Share common telemetry script while preserving each edition's original payload exactly. | Checked on Linux and Windows GNU |
| F-320–321 | Share SSH listener parsing and bounded capture without changing authentication, native callbacks, or UI. | Checked on Linux and Windows GNU |
| F-411 | Share equivalent sensor data and counter collectors; preserve data and platform-specific behavior. | Checked on Linux and Windows GNU |
| F-412 | Share common Bluetooth backend parsers/commands with no UI changes. | Checked on Linux and Windows GNU |
| F-530 | Keep local script sudo askpass credentials as private data rather than executable text, sharing setup across editions. | Checked on Linux and Windows GNU |
| F-531 | Share identical local script privilege checks while retaining native stubs and output text. | Checked on Linux and Windows GNU |
| F-322 | Share backend terminal/SSH configuration import helpers while preserving parsing, trust policy and output. | Checked on Linux and Windows GNU |
| F-323 | Update locked Tokio to the nearest release covering the RustSec I/O-safety advisory. | Checked on Linux and Windows GNU |
| F-324 | Share equivalent SSH transport and listener backend helpers. | Checked on Linux and Windows GNU |
| F-325 | Share equivalent remote power action helpers without altering authorization or messages. | Checked on Linux and Windows GNU |
| F-413 | Share clipboard codecs and VNC MIME queries without edits to viewer or input files. | Checked on Linux and Windows GNU |
| F-124 | Share saved configuration while preserving the platform defaults and credential redaction. | Checked on Linux and Windows GNU |
| F-125 | Share the service lifecycle, health, logs and terminal backend with native adapters. | Checked on Linux and Windows GNU |
| F-126 | Share power profiles and keep the Linux charge-limit safeguards. | Checked on Linux and Windows GNU |
| F-127 | Share process inspection while preserving platform identity checks. | Checked on Linux and Windows GNU |
| F-128 | Share systemd unit/service handling and retain the native Windows service backend. | Checked on Linux and Windows GNU |
| F-129 | Share port detection and retain both process-identity policies. | Checked on Linux and Windows GNU |
| F-414 | Share the equivalent remote desktop tunnel backend and keep original SSH options. | Checked on Linux and Windows GNU |
| F-326 | Bind Windows tunnel askpass to the saved host while retaining the trust policy and prompt behavior. | Checked on Linux and Windows GNU; native not run |
| F-415 | Prefer the locked Poetry environment over an exported requirements file when applicable. | Checked on Linux and Windows GNU; native not run |

## Previous audit evidence

| Prior audit | Disposition for this work |
| --- | --- |
| [App audit](../APP_AUDIT.md) and [desktop roadmap](../AUDIT_FIX_ROADMAP.md) | Their original baseline predates OS-backed SSH credential references, atomic config replacement, guarded actions, and subprocess limits. Preserve those changes. First-use fingerprint enrollment, remaining password transport, release trust, and native measurements remain open. |
| [Remote desktop audit](audit/AUDIT.md) and [remediation roadmap](audit/ROADMAP.md) | Preserve install, audio, clipboard and service behavior. Shared protocols compile, but the native viewers and installers still need live verification. No viewer or settings UI code changes in this follow-up. |
| [Docker audit](docker/AUDIT.md) | Prior rounds already added session reuse, per-resource batched reads, stale inventory and cancellation. No new performance claim without SSH measurements. Keep detailed historical findings rather than marking them all resolved. |
| [Dockerize preset audit](docker/DOCKERIZE_AUDIT.md) | Base includes the custom npm-start and Caddy routing fixes. Retain the preset coverage and manual Dockerfile routes; builds and startup across the matrix are not verified here. |

See [architecture](ARCHITECTURE.md), [security notes](SECURITY.md), the [Docker guide](DOCKER.md), and [open verification](TODO.md).

## Backend checkpoint result

| Rust measure | Original baseline | Checkpoint 1 | Backend checkpoint |
| --- | ---: | ---: | ---: |
| Physical lines | 238,660 | 214,191 | 198,367 |
| Estimated physical non-test lines | 209,913 | 190,594 | 177,135 |
| Tracked Rust files | 407 | 415 | 464 |

- This series adds 13,181 and removes 29,005 Rust lines, net −15,824 physical lines since checkpoint 1. The total estimated non-test reduction is 32,778 lines (15.62%); this does not meet the 30% target. The count uses tracked Rust source and syntax-based test exclusion; assets, lockfiles, and docs do not count toward it.
- The second series leaves UI files and assets outside the backend diff. The legacy Python launchers, Docker resource workflows, credential types, and platform features remain available.
- The lockfile rebuild drops Cargo Audit from 11 baseline vulnerabilities to 3. Cargo Deny still flags those 3, one maintenance advisory, and 8 yanked-version warnings. The Tokio patch clears a separate I/O-safety advisory tracked by Cargo Deny. Nothing is suppressed.
- The remaining vulnerability entries are `quick-xml 0.30.0` (two advisories, constrained by the current D-Bus XML chain) and `rsa 0.10.0-rc.18` (one advisory, constrained by the current RDP stack). Fixes require coordinated upstream updates. Replacing the unmaintained `chrono` crate is separate work.
- The saved branch's source is verified by Linux and Windows GNU Cargo check and Clippy, with warnings still present. Bash syntax and workflow configuration are checked without running installs or release jobs. Test fixtures compile; `cargo test`, `cargo build`, `cargo run`, native packaging and desktop runtime were not used.
- Live SSH/Docker and Windows password-prompt compatibility are unverified. First-use fingerprint enrollment and legacy remote script password transport remain open. A disposable host and before CSV are needed for any measured SSH speed work. No feature deletions are approved or required by this checkpoint.

## Docker installation audit (backend-only follow-up)

| ID | Planned scope | Status |
| --- | --- | --- |
| F-540–544 | Linux distro and architecture support, package source and CLI/Engine recipes. | Checked; native install not run |
| F-550–552 | Windows CLI, Desktop, WSL prerequisites, and supported client/architecture rules. | Checked; native install not run |
| F-560–564 | Target and fact binding, privilege/stdin separation, native versus remote execution and readiness safety. | Checked; native install not run |
| F-570 | Non-installing syntax checks and an explicit operating-system acceptance matrix. | Checked; native install not run |

No UI changes, destructive installs, personal computer connections, live SSH, or Cargo build/test/run are in this audit. Actual package and daemon startup tests require disposable native fixtures.
| F-540 | Gate APT release and architecture, retain signed-source behavior, and prevent package conflicts. | Backend checked; native install not run |
| F-541 | Gate RPM release and architecture and validate repository/CLI-to-Engine transitions. | Backend checked; native install not run |
| F-542 | Route Alpine and Arch through their native package/service policies without full-system upgrades. | Backend checked; native install not run |
| F-543 | Check the pinned standalone CLI archive and checksum and preserve no-clobber writes. | Backend checked; native install not run |
| F-550 | Apply separate supported Windows client build floors for Docker Desktop. | Backend checked; native install not run |
| F-551 | Audit PowerShell WSL readiness and installer prerequisites. | Backend checked; native install not run |
| F-552 | Apply appropriate native WinGet CLI and Windows Server gating. | Backend checked; native install not run |
| F-560 | Bind the reviewed facts to the selected target and strict verified SSH session. | Backend checked; native install not run |
| F-561 | Separate privileged installer stdin from sudo credentials, including when no prompt is needed. | Backend checked; native install not run |
| F-562 | Reject ambiguous scan output and existing unsupported daemon/service setups. | Backend checked; native install not run |

- **F-563:** Reject duplicate or contradictory fields in the platform detection response before planning commands.
- Installer coverage, upstream documentation, and intentionally unrun native cases: [Docker installer audit](docker/INSTALLATION_AUDIT.md).
- **F-544:** On a fresh Linux Engine plan, leave retained daemon configuration untouched and require manual review.
- **F-564:** Reject sudo input above the upstream response limit without changing passwordless, direct, or doas install routes.

# `materaudit`: non-Docker audit

## Phase 0: baseline

**F-001 (baseline, informational).** Source `2612fe67d282b3fa1ec388d6f43774c1270a8f97`, local rollback tag `pre-depthaudit2`. The workspace already includes both desktop applications and `launcher-core` (`Cargo.toml:1–4`); retained that workspace rather than creating a second one. Scope excludes `shared/docker/**` except essential shared-API compile fixes. No user settings, devices, or servers were accessed.

| Area | Tracked Rust files | Physical lines | Estimated non-test lines |
| --- | ---: | ---: | ---: |
| Linux app | 70 | 55,886 | 52,647 |
| Windows app | 70 | 66,537 | 61,628 |
| Shared, excluding Docker | 120 | 45,278 | 37,382 |
| Total | 260 | 167,701 | 151,657 |

Physical totals count comments and blank lines. The estimate excludes test paths, `#[test]` items and `#[cfg(test)]` AST spans; it does not resolve conditional macro expansions. The 25% target from this branch would require removing 37,915 estimated non-test lines. These figures are not comparable to reductions measured against the earlier Docker audit base.

The 15 largest physical non-Docker Rust files below use L = `server_launcher_rust/src/`, W = `server_launcher_windows/src/`, S = `shared/`.

| Path | Lines | Path | Lines |
| --- | ---: | --- | ---: |
| W/app.rs | 8,515 | L/app.rs | 6,706 |
| W/sensors.rs | 6,224 | L/adb_view.rs | 6,023 |
| W/adb_view.rs | 4,354 | S/remote_desktop/setup/plan.rs | 3,587 |
| L/sensors.rs | 3,159 | W/remote_desktop/viewer.rs | 3,123 |
| L/remote_desktop/viewer.rs | 2,947 | W/app/sensors/processes.rs | 2,771 |
| S/launcher_logs_view.rs | 2,604 | L/app/sensors/processes.rs | 2,116 |
| W/app/systemd.rs | 1,870 | W/adb.rs | 1,790 |
| W/apps/ui.rs | 1,772 | | |

### Feature and entry-point inventory

| Feature | Source entry points |
| --- | --- |
| Servers, process manager, saved scripts and commands | S/service/lifecycle.rs, S/procmgr/mod.rs; L/W/scripts.rs and commands.rs |
| Linux systemd and Windows services | S/systemd/services.rs, S/systemd/windows_services.rs; Windows local systemd editing is not supported |
| SSH and file transfer | S/remote/transport.rs, L/W/app/ssh/files/transfers.rs |
| Android devices and backup cockpit | L/W/adb_view.rs and adb modules; `--adb-cockpit` dispatches to Tauri |
| Sensors, package management | L/W/sensors.rs, L/apps/linux.rs (DNF/APT), W/apps/windows.rs (WinGet) |
| Bluetooth, Wi-Fi, power | S/bluetooth, L/W/wifi.rs and power.rs, S/remote/power.rs |
| RDP, VNC, setup | L/W/remote_desktop, S/remote_desktop/setup |
| Logs, updater, autostart, theme | S/launcher_logs.rs, S/launcher_logs_view.rs, S/updater.rs, release_manifest.py, L/W/autostart.rs and theme.rs |

The default desktop and native remote desktop viewer run in egui. Tauri is live: ADB's cockpit launch (L/adb_view.rs:772, W/adb_view.rs:793) selects it in `main.rs`; its `backup_full` command backs up an Android device, not this application's configuration. Do not remove it as dead code.

### Measurements to take before behavioral changes

The source contains 317 `request_repaint` calls, 57 `request_repaint_after` calls and 40 `thread::sleep` calls outside shared Docker. They are review candidates, not measured CPU hotspots. The literal counts (1,289 RGB, 643 direct egui buttons, 2,911 size calls and 1,272 radius calls) include distinct and nonvisual cases. Tokenize exact values only. Settings starts at 1,141/1,182 lines (Linux/Windows).

| BEFORE measurement | Linux | Windows |
| --- | --- | --- |
| Idle per screen, visible (including unfocused) and minimized | Not run | Not run |
| RDP idle/scroll/video/typing: frame, CPU, network and latency stats | Not run | Not run |
| VNC idle/scroll/video/typing: frame, CPU, network and latency stats | Not run | Not run |
| Keyboard routing and clipboard image exchange on native fixtures | Not run | Not run |

Record OS, app commit, remote protocol and server, resolution, scaling, session quality and sample duration before comparing runs. Use a disposable fixture, use only synthetic input and clipboard images, and collect aggregate logs. The cloud audit has no native Windows GUI or real RDP/VNC fixture. No speedup or live bug resolution is claimed from compilation.

### Configuration and native boundaries

`shared/config.rs:285–435` reads the active typed JSON and legacy fallbacks; saving is atomic and refuses an unreadable existing file, but typed serialization drops unknown keys. The `env` and `headers` maps can contain plaintext values. SSH/RDP/VNC profiles hold OS-store bindings. No real `servers.json` was supplied or opened; the evidence here is source-only.

Both desktop binaries read theme state before construction, and construction reconnects or auto-starts some background work. Any app lock must gate both steps, not just obscure the existing window. The independent viewer, RDP startup and SSH askpass are also configuration consumers. The ADB cockpit does not expose this settings file. Power and sensor integrations reviewed so far are not independent readers of the launcher JSON. Older Python launchers use their own adjacent JSON files; do not delete data from ambiguous legacy locations while migrating the native launcher. Separate certificate trust and history files are not yet part of a vault.

### Baseline Cargo evidence

- Rust 1.100.1, locked Linux `cargo check --workspace --all-targets`: passed with warnings.
- Locked `cargo check -p server_launcher_windows --all-targets --target x86_64-pc-windows-gnu`: passed with warnings. Windows package Clippy also exited successfully with pre-existing warnings (197 in the binary, 202 in the test check, counting repeated warnings).
- Cross-checking the entire workspace as Windows exposed an existing Linux-edition compile error: five shared Docker call sites reference `crate::commands::hide_console`, which is only defined in the Windows edition. This is distinct from the scoped Windows edition check.
- No application binaries, Cargo tests, or live sessions were run. Linux Clippy is being collected separately.

### F-600 · Phase 0: platform inventory and idle baseline (low)

At `2612fe67`, neither launcher update loop (Linux `src/app.rs:2903`,
Windows `src/app.rs:3179`) records idle frames. **UNVERIFIED**: add an optional
debug counter only, without scheduling work. No runtime gain is claimed.

#### Reproducible native baseline

Using an existing debug executable, set `SL_FRAME_TRACE=1` at launch and
redirect stderr (on Windows use `Start-Process` with `-RedirectStandardError`).
Keep only `[sl-frame]` lines when sharing. egui 0.29 has no `frame_nr()`;
count the first pass of each main-window update, ignoring layout retries.
A sample spans at least one second of a stable tab/minimized state. `None`
means the OS did not report minimization, not necessarily visible. There is
no timer: no updates means no sample, not a measured zero. Detached viewers
and Tauri are separate processes; record them separately.

Repeat for each available main tab and Settings section, without input or
jobs. Note OS, commit, profile, resolution, scale, selected view, active
services and poll intervals. After 10 s settling, sample 60 s visible and
60 s minimized, three runs each. Use `pidstat -u -p <pid> 1 60` on Linux;
on Windows use the process-specific Performance Monitor % Processor Time
counter (confirm PID). Report median run means as percent of one core and
compare identical workloads. Measure CPU with tracing off, repaints separately.

| OS / screen | Visible CPU / frames per s, BEFORE → AFTER | Minimized CPU / frames per s, BEFORE → AFTER |
| --- | --- | --- |
| Linux / each screen | Not run → Not run | Not run → Not run |
| Windows / each screen | Not run → Not run | Not run → Not run |

### Shared presentation: native visual acceptance

Each item below is low-risk duplication, **UNVERIFIED visually**. Source
comparisons retain comments, byte-exact Rust literals and identifiers,
ignoring only layout whitespace and optional separator commas unless noted.
No screenshots or native GUI runs were available. For every affected screen,
capture baseline and candidate separately on Linux and Windows using the same
display scale, font set, window dimensions, locale, mock data and scroll
position. Repeat each theme and accent at 800×500 and 1200×780. Compare
matched screenshots at 1:1, checking all text, button states, spacing,
icons, cards, hover/selection/focus and clipping; ignore only moving content.
Exercise the list/detail, empty, populated, busy, error, context-menu and
modal states where available. Record OS, theme, state and differences; any
unexplained pixel change fails. Do not use real secrets in screenshots.

- **F-602**: L/W `src/app/servers.rs:1` duplicate the server list and cards; compile one implementation from `shared/`.
- **F-603**: L/W `src/app/ssh/files.rs:1` and `app/ssh/files/backend.rs`, `app/ssh/files/model.rs`, `app/ssh/files/ui.rs`, `app/ssh/files/transfers.rs` duplicate the remote file browser and transfers; compile one implementation from `shared/`. Keep the existing Windows-only case fold when checking duplicate clipboard names, retaining borrowed case-sensitive names elsewhere.
- **F-604**: L/W `src/app/ssh/terminal.rs:1` duplicate the remote terminal; compile one implementation from `shared/`.
- **F-605**: L/W `src/apps/install.rs:1` and `apps/linux.rs`, `apps/remote.rs` duplicate the installer and package discovery; compile one implementation from `shared/`.
- **F-606**: L/W `src/lucide.rs:1` duplicate the Lucide definitions and font setup; compile one implementation from `shared/`. The asset roots moved relative to the module; both crates' Lucide and Inter files are byte-identical. Continue embedding each crate's own fonts.

### F-618 · CI checkout scope (low)

At baseline, build-and-publish.yml:26,111,297, linux-tarball.yml:16 and
windows-store-package.yml:17 rely on [checkout's default Git credential
persistence](https://github.com/actions/checkout/blob/11d5960a326750d5838078e36cf38b85af677262/action.yml#L47-L49).
Disable it at all five sites: changelog generation needs only the existing local
history, and [release publishing gets its own token](https://github.com/softprops/action-gh-release/blob/3bb12739c298aeb8a4eeaf626c5b8d85266b0e65/action.yml#L42-L45).
All 20 external action uses are pinned to full SHAs; the reusable workflow
is local. Default contents:read and publish-only contents:write are unchanged.
YAML structure and actionlint checked; hosted builds and releases not run.

### F-953 · Linux updater fallback (medium)

At `533113bc`, `shared/updater.rs:133–138` missed the three names emitted by
`shared/release_manifest.py:19–21` when `latest.json` was unavailable (404).
A six-package synthetic release reproduced the omission: only three Windows
keys survived. Also match the tag’s exact Linux x64 filenames, retaining legacy
names, duplicate rejection and the existing URL, digest and size checks.
After the change the same fixture preserved all six keys, URLs, sizes and
digests. No download, install, GitHub write or normal manifest change.

### Additional shared modules (low, visually UNVERIFIED)

Use the native acceptance checklist above for each shared screen.

- **F-614**: L/W `src/adb_view.rs:518/553` duplicate the device views and controls; share one implementation after comparing syntax, comments and literals (ignoring equivalent single-expression braces and optional punctuation). Device enrollment and the Windows-only setup worker remain platform-local.
- **F-615**: L/W `src/app/sensors/processes.rs:4/4` duplicate the process dialogs and actions; share one implementation after comparing syntax, comments and literals (ignoring equivalent single-expression braces and optional punctuation). The Top Apps table remains platform-local.
- **F-608**: L/W `src/app/server_detail.rs:1` duplicate the server detail panel; compile one implementation from `shared/`. Equivalent after checking single-expression closure or match-arm braces and optional punctuation.
- **F-617**: L/W `src/app/listeners.rs:254/275` duplicate the listener overview; share one implementation after comparing syntax, comments and literals (ignoring equivalent single-expression braces and optional punctuation). Keep search-icon sizes 12.0 / 14.0 in the respective original modules.
- **F-612**: L/W `src/theme.rs:1` duplicate the theme palette and exact style values; compile one implementation from `shared/`. Equivalent after checking single-expression closure or match-arm braces and optional punctuation.
- **F-609**: L/W `src/app/commands.rs:1` duplicate the saved command view; compile one implementation from `shared/`. Equivalent after checking single-expression closure or match-arm braces and optional punctuation.
- **F-610**: L/W `src/app/scripts.rs:1` duplicate the script list view; compile one implementation from `shared/`. Equivalent after checking single-expression closure or match-arm braces and optional punctuation.
- **F-611**: L/W `src/app/ssh/listeners.rs:1` duplicate the remote listener panel; compile one implementation from `shared/`. Equivalent after checking single-expression closure or match-arm braces and optional punctuation.
- **F-616**: L/W `src/app/systemd.rs:658/1017` duplicate the service file view; share one implementation after comparing syntax, comments and literals (ignoring equivalent single-expression braces and optional punctuation). Local service support and dependency handlers are unchanged.

### Follow-up source sharing (base `7c6739b3`)

- **F-890 (low, refactored):** Both editions’ `src/apps/mod.rs:20` repeat the manager. Outside the update-result loop, 2,693 Rust tokens match after ignoring formatting and optional trailing commas in imports and calls. Share the manager in `shared/apps/manager.rs`. Keep each loop local: only the Windows edition on Windows excludes non-Winget update results. No changes to package actions, visuals or privileges.
- **F-840 (low, refactored):** The first 137 lines of both `src/app/sensors/charts/power.rs:1` files are byte-identical. Share that renderer in `shared/app/sensors/charts/power.rs`. Keep the Windows-only estimation model, both call sites, color values and 100 ms animation timing unchanged. No native pixel or CPU claim.

### F-891 · Package name sorting (low, synthetic evidence)

`shared/apps/manager.rs:351` at `e678b0ea` allocated two lowercase strings per name comparison when package discovery or a filter change rebuilt the list. Fold ASCII bytes in the comparator only when **both** names fit in 16 bytes. Longer common prefixes slowed the unbounded version; longer and non-ASCII names keep full Unicode lowercase. No key cache, new dependency, scan scheduling change or change to the unstable sort and its tie rules.

Paired synthetic `rebuild_filter` CPU, **microseconds per rebuild** for 4,096 entries, before → after. Both edition models ran on **one Linux test system**, not native Windows. The standalone fixture compiled the actual method and model types with an unused icon placeholder (`rustc 1.100.1 -O`). Four warm-up pairs preceded 24 alternating-order pairs; these are process CPU medians.

| Generated names | Linux model | Windows model |
| --- | ---: | ---: |
| Short ASCII packages | 1,854.50 → 1,012.25 | 1,722.25 → 964.25 |
| Every fifth name includes Unicode | 3,136.50 → 2,639.75 | 2,972.25 → 2,476.25 |
| All include Unicode | 9,868 → 10,085.50 | 9,359 → 9,286 |
| 24 bytes, common prefix | 1,544.50 → 1,604 | 1,617 → 1,589.50 |
| 32 bytes, common prefix | 1,250 → 1,252.50 | 1,170 → 1,206.50 |

All 10,800 filter, sort, direction and search cases returned the same full index sequence, including ties. The short ASCII and mixed cases used less CPU in all 24 pairs. Fallback cases varied, up to 3.9% slower here. This is **not** a measurement of idle CPU, frame rate, package scan duration or the desktop application.

For these three follow-ups alone, estimated non-test Rust outside `shared/docker` changed 122,806 → 122,462 (manager) → 122,326 (waveform) → 122,338 (sort). No feature or visual changes were intended.

### Sensor page follow-up

- **F-892 (low, refactored):** Both editions' `src/app/sensors/bluetooth.rs:7` share 5,435 normalized tokens after excluding the Windows-only local panel. Move the common dashboard to `shared/app/sensors/bluetooth.rs`. Keep the early return inside the Windows edition only, still guarded by `#[cfg(windows)]`. Its controls, the remote 5/15-second intervals and the common view remain unchanged. Source comparison is not a live device or pixel test.
- **F-893 (low, refactored):** Both editions' `src/app/sensors/data_usage.rs:7` share 2,625 normalized tokens, except for the local interface caption. Keep the exact caption selection in each edition, including the Windows edition's non-Windows fallback. `shared/app/sensors/data_usage.rs` owns the unchanged charts, counters and remote caption. Native screens remain unverified.

Continuing the same isolated estimate, Bluetooth changes 122,338 → 121,878 and Data Usage → 121,681. All five follow-ups together remove 1,125 non-test lines (1,113 physical Rust lines, net). Recount after integrating other branches.

### F-894 · ADB cockpit duplication (low)

`server_launcher_{rust,windows}/src/tauri_app.rs:1` matched in all 5,253 normalized tokens; only two commands differed in formatting and equivalent closure/trailing separators. Include one file per edition at the existing module scope, with the same Tauri command names, invoke registrations, device behavior and presentation bridge. The Tauri macro still loads each package's own context via its manifest directory. Native WebView and device interactions remain unverified.

### F-895 · Sensors Top Apps table duplication (low)

`server_launcher_{rust,windows}/src/app/sensors/processes.rs:6` shared 9,839 normalized table tokens after setting aside the native Task Manager link, process grouping and label variants. Keep those exact differences in each edition. Share the rendering and its typed interaction result. Both editions retain byte-for-byte keyboard handling, selection updates and actions after the table. No new process launches, style or timing changes; native pixels and interactions remain unverified.

### F-896 · Shared Windows package discovery (low)

Both editions compile a Windows Apps backend at `src/apps/windows.rs`. Ten inventory, details and parser items are byte-identical and can share source. The local registry and Store discovery, PowerShell encoding, icon handling, application launch, update checks and ordering, privilege handling, and all package mutations remain in the respective edition. The remaining local source in both editions is checked byte-for-byte. No command, privileges, native behavior or package policy changed; no real package jobs ran.

### F-897 · Shared package model (low)

Both editions' `src/apps/model.rs` share their package records, source labels, sort columns, actions and events. Use one shared definition for those matching items. Keep the two `AppFilter` enums, filter rules and ordering in their original modules; no filter options or layouts change. Only the `ClearData` action's field formatting differed in shared items. No package job or native UI was run to verify the refactor.

## Consolidated `materaudit` checkpoint

### Main changes

1. Share equivalent Linux and Windows implementations for desktop sessions, ADB, servers, listeners, settings, package discovery and sensor views, while retaining native adapters and intentional differences.
2. Report Windows native-input routing without recording typed keys; keep egui modifier handling until native input is ready.
3. Default clipboard images on only for native RDP profiles that already permit outgoing clipboard data, with a Settings default and the existing session override. SSH clipboard bridges remain opt-in.
4. Add opt-in input, clipboard and frame/transport counters, plus compiled fixtures and a native test matrix.
5. Provide a verified, no-clobber encrypted backup export and a read-only, count-only preview. Settings clearly separates backup encryption from active storage.
6. Validate legacy imports before mutation, preview a Merge, stage changes, publish only after atomic save, and preserve matching credential bindings instead of silently erasing omitted references.
7. Preserve forward-compatible fields on the config root, server records and global desktop settings; use current-user DPAPI directly on Windows and expire remembered sudo passwords.
8. Validate RDP certificate pin files, suppress Linux process dumps when the OS allows it, and isolate per-run script status from older workers.
9. Redesign only Settings, adding responsive navigation and Security status. Other changes share source-equivalent code; native pixel parity has not been checked.
10. Fix Windows update archive selection, avoid retained checkout tokens in CI, and repair the existing whole-workspace Windows cross-check.

### Five open risks and verification limits

1. **Active vault not enabled.** Active JSON remains readable, including secret-bearing env/header values. OS-wrapped active storage, secure independent-reader handoff, startup lock, automatic migration and backup rotation require separate verification. Encrypted export is not encrypted restore or Replace.
2. **Native desktop behavior is UNVERIFIED.** The input fix addresses a proven readiness transition, not a confirmed root cause on a real Windows host. Clipboard rendering, existing DPAPI blobs and LF/CRLF trust pin compatibility all need the [native matrix](AUDIT-REMOTE.md).
3. **No measured speedup or native pixel proof.** Before/after CPU, frame rate, dirty regions and latency were not collected on native machines. The opt-in instrumentation and manual checklist make those tests reproducible; compilation does not establish either result.
4. **Known supply-chain risk.** Three existing RustSec vulnerability advisories remain, alongside warning findings; the updater checks bytes against release metadata but has no separately trusted signature.
5. **Credential and process boundaries.** Separate OS-store items cannot be transacted with the JSON file. A crash can leave an orphaned new credential. Remote script sudo delivery, process-tree cleanup and full nested schema retention remain open. With legacy Merge, settings such as the global RDP clipboard preference and log policy are intentionally left as the current app's values, not restored.

Do not assume Tauri is dead: the ADB cockpit uses it. No cut was approved. If live app lock is enabled in a later change, the launch gate must cover start-at-login, tray, and a second instance, and defer autostart jobs until successful unlock. Native profiling, screen comparison, and real desktop tests remain user-run. See the [data format](DATA_FORMAT.md), [cut list](CUTLIST.md), and [open items](TODO.md).

### LOC by phase

The ledger groups commits by finding phase; preparation and integration overlapped. Totals are physical tracked Rust lines outside `shared/docker/**`. Tests, comments and blank lines are included in the physical ledger. The separate non-test estimate uses the same original AST exclusions.

| Phase | Before | After | Net lines | Commits before this summary |
| --- | ---: | ---: | ---: | ---: |
| 0: Baseline | 167,701 | 167,753 | +52 | 2 |
| 1: Remote desktop behavior and traces | 167,753 | 163,457 | -4,296 | 7 |
| 2: Storage, credentials and backups | 163,457 | 163,546 | +89 | 12 |
| 3: Shared matching UI and platform code | 163,546 | 138,023 | -25,523 | 18 |
| 4: Settings/Security surfaces | 138,023 | 138,237 | +214 | 2 |
| 5: Performance measurements and boundaries | 138,237 | 138,331 | +94 | 2 |
| 6: Other hardening and audit | 138,331 | 138,443 | +112 | 7 |

Physical Rust: **167,701 → 138,443** (net **−29,258**). Estimated non-test Rust: **151,657 → 123,457** (net **−28,200**, **18.59%**). The 25% target was not reached. No feature cut or whitespace compaction was used to chase it.

The patch starts at `2612fe67d282b3fa1ec388d6f43774c1270a8f97` (`pre-depthaudit2`). Verify it with `git am --3way` in a clean review branch and compare the replay tree. The verification scope is locked workspace Cargo check and Clippy with all targets on Linux and Windows GNU, actionlint, and tracked shell-script syntax. No Cargo build/test/run, no execution of the new application, and no installations or real remote sessions are part of this checkpoint.
