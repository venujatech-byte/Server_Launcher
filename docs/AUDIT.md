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

Previously measured non-test Rust baseline: 209,937 lines.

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
| F-401 | Medium | `src/modals.rs` and server host form | Share exact duplicate UI bodies and preserve both layouts. | In verification |
| F-402 | Medium | `remote_desktop/probe.rs` | Share identical probe helpers without changing commands or sequence. | In verification |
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
