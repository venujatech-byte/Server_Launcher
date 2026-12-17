# Depth audit structure

At checkpoint 1 the apps still used separate Cargo packages with shared source:

- **Platform app packages**: `server_launcher_rust/` and `server_launcher_windows/` retain their entry points and native integrations.
- **Shared remote desktop**: `shared/remote_desktop/setup/` contains installers and bundled scripts. The common keyboard maps, profiles, editor and session helpers live beside it. The shared probe fragments are in `shared/remote_desktop/probe/`; native differences remain in each app.
- **Shared dialogs**: `shared/modals/` contains the common form rendering, host editing, templates, and dialog state. The platform shells select their existing layout.
- **Docker**: `shared/docker/` contains engine access, jobs and resource workflows. Modules with children keep their roots in the corresponding folders where already migrated. See [Docker code map](docker/CODE_MAP.md).
- **Unchanged entry points**: the Python launchers and advanced Docker features are still available.

Workspace and lock consolidation followed in the backend-only checkpoint below. Native runtime, packaging and live performance verification remain separate from Cargo checks.

## Backend-only follow-up

- `Cargo.toml` at the root owns the workspace and release profile. The root `Cargo.lock` is the lock for both desktop packages.
- `shared/` doubles as the source area and the small `launcher-core` package. The core starts with the shared log engine; the app crates keep their native entry points.
- Shared saved configuration, device helpers, protocol code, telemetry, and SSH utilities are backend modules. Native services and platform-specific support retain their existing policies. The UI, web assets and desktop layouts are not part of this refactor.
