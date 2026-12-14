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
| F-101 | Low | `shared/docker/*` module roots | Replace sibling module roots with directory `mod.rs` without changing behavior. | Planned |
