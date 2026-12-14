# Main application source map

The application still renders the same screens in the same order. The frame lives in each edition's `src/app/runtime.rs`. Rendering that used to be inline in the frame now has an explicit entry point per page, panel or dialog.

- `shared/app/pages/workspace_router.rs` dispatches to the local or SSH workspace; the ADB and Docker entry points still use their existing implementations.
- `shared/app/pages/local_workspace.rs` and `ssh_workspace.rs` hold the page layout for those workspaces.
- `shared/app/layout/machine_rail.rs` is the machine picker. Each edition still owns its distinct toolbar in `src/app/layout/toolbar.rs`.
- `shared/app/popups/` has one file per extracted popup workflow: SSH host editor, server editor, process context menu, remote start/reboot/shutdown, palette, script editor, script sudo, saved command editor, service creator, and notifications. The platform close-confirmation handlers remain separate.
- `shared/app/layout/process_sampling.rs` owns the existing frame-driven process polling, without changing its cadence.

The shared files use the repository's existing application-module include pattern. They retain private access to application state without widening the API. The former SSH-host editor's early exit still returns before later popups and repaint scheduling for that frame. Identical variants were compared by parsed Rust tokens, allowing formatting and terminal separators to differ. Both workspace targets compiled; screenshots and live behavior were not exercised.

## Supporting code

Each `app.rs` now holds state definitions, module wiring and a few small entry points. Linux went from 6,127 to 1,082 lines; Windows went from 7,854 to 996. This is largely a move into dedicated files, not deletion of features.

- `src/app/startup.rs`: construction and platform initialization.
- `app/services/`: service lifecycle, inline terminal, script execution, systemd queries and actions. Shared implementations live in `shared/app/services/` where both editions matched.
- `app/sensors/`: formatters, metric history, refresh jobs, and individual chart implementations under `charts/`; this sits alongside existing files for sensor tabs.
- `app/layout/` and `app/tests/layout.rs`: reusable visual components and layout fixtures; platform toolbar differences remain separate.

Verification expanded the new includes and compared the old and new AST items, including comments, attributes and singleton tuples. The only path adjustment was the existing startup icon's relative asset path. Locked Cargo checks passed for the Linux and GNU Windows workspaces.

## Popup implementations

The platform `src/modals.rs` files are now 47-line module maps. Script, remote-start and command-palette renderers have separate files with their original edition-specific layouts and options. The shared command editor, service creation, reboot and shutdown popups are also separate. The SSH host editor keeps its window and validation in `shared/modals/ssh_host.rs`; General, SSH, RDP and VNC bodies are named files in `shared/modals/ssh_host/`. Native renderers match byte-for-byte; the tab bodies match in parsed structure apart from the explicit reborrow for reporting a modal result. Both locked workspace checks passed; native rendering remains unverified.
