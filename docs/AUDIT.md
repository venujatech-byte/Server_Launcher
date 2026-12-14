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
