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
| F-403 | Medium | `remote_desktop/rdp.rs` and `rdp_clipboard.rs` | Share exact common RDP helpers and keep platform-specific paths. | In verification |
| F-404 | Medium | `remote_desktop/vnc.rs` | Share exact common VNC helpers and keep platform-specific paths. | In verification |
| F-405 | Medium | `app/commands.rs`, `app/listeners.rs` | Share exact duplicate desktop command and listener helpers. | In verification |
| F-406 | Medium | ADB backend and viewer | Share exact duplicate ADB helpers without changing native platform handlers. | In verification |
| F-407 | Medium | `app/sensors/` | Share equivalent sensor UI while retaining Windows-only controls. | Planned for next checkpoint |
| F-212 | Medium | `shared/docker/page/connection.rs` | Clarify unverified key, changed key, sign-in, access, CLI and daemon errors without echoing remote diagnostics. | In verification |
| F-213 | Low | `shared/docker/containers/row_menu.rs` | Explain disabled row actions rather than leaving controls without feedback. | In verification |
| F-215 | Low | `shared/docker/mod.rs` | Import test-only helpers only within test scope. | In verification |
| F-216 | Low | `shared/docker/jobs/backend.rs` | Remove a private job submission passthrough. | In verification |
| F-217 | Low | `shared/docker/containers/details.rs` | Use a single selection check for all detail tabs. | In verification |
| F-218 | High | Windows `app.rs` systemd queue | Require previously verified SSH host keys and ignore project CWD for Docker daemon restart. | In verification |
| F-219 | Medium | Windows `app.rs` systemd results | Report remote Docker restart results in Jobs and refresh the active engine. | In verification |
| F-002 | Medium | `remote_desktop/setup/`, platform key maps | Share the installer implementation, script assets, and input mapping. | Fixed |
| F-003 | High | `.github/workflows/build-and-publish.yml` | Limit write permission to the release publishing job. | Fixed |
| F-005 | High | `shared/docker/transport/ssh_engine.rs` | Constrain noninteractive SSH sessions and preserve explicit forwarding behavior. | Fixed |
| F-008 | Medium | `.github/workflows/` | Pin third-party actions to verified upstream commits. | Fixed |
| F-110 | Medium | Remote-desktop profiles, editor and session helpers | Use shared implementations for identical platform code. | Fixed |
| F-310 | High | SSH control socket directory | Use owner-only access from creation. | Fixed |
| F-311–312 | High | SSH diagnostics and common quoting | Hold remaining checked changes for the next checkpoint. | In verification |
| F-313–317 | High | Cargo dependency locks | Narrow security updates after workspace lock consolidation. | Pending integration |

## Checkpoint 1

- Original Rust tree: 238,660 physical lines, 209,913 estimated non-test lines.
- Checkpoint Rust tree: 214,191 physical lines, 190,594 estimated non-test lines.
- Git Rust diff: 13,379 additions, 37,848 deletions; net reduction 24,469 physical lines.
- Estimated non-test reduction: 19,319 lines (9.20%). No user-visible feature removed.
- Workspace and lock consolidation is not part of this first checkpoint. It and further duplicate reductions are tracked for the next patch.
- Live SSH/Docker before/after measurements and desktop UI verification are not available. No SSH speed improvement is claimed.
