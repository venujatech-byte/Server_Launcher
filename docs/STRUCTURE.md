# Depth audit structure

Checkpoint 1 continues to use the platform Cargo packages with shared source:

- **Platform app packages**: `server_launcher_rust/` and `server_launcher_windows/` retain their entry points and native integrations.
- **Shared remote desktop**: `shared/remote_desktop/setup/` contains installers and bundled scripts. The common keyboard maps, profiles, editor and session helpers live beside it. The shared probe fragments are in `shared/remote_desktop/probe/`; native differences remain in each app.
- **Shared dialogs**: `shared/modals/` contains the common form rendering, host editing, templates, and dialog state. The platform shells select their existing layout.
- **Docker**: `shared/docker/` contains engine access, jobs and resource workflows. Modules with children keep their roots in the corresponding folders where already migrated. See [Docker code map](docker/CODE_MAP.md).
- **Unchanged entry points**: the Python launchers and advanced Docker features are still available.

Next: integrate the workspace and lock, finish native/platform factoring, and verify before claiming performance or a clean Clippy run.
