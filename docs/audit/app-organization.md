# Main application source map

The application still renders the same screens in the same order. The frame lives in each edition's `src/app/runtime.rs`. Rendering that used to be inline in the frame now has an explicit entry point per page, panel or dialog.

- `shared/app/pages/workspace_router.rs` dispatches to the local or SSH workspace; the ADB and Docker entry points still use their existing implementations.
- `shared/app/pages/local_workspace.rs` and `ssh_workspace.rs` hold the page layout for those workspaces.
- `shared/app/layout/machine_rail.rs` is the machine picker. Each edition still owns its distinct toolbar in `src/app/layout/toolbar.rs`.
- `shared/app/popups/` has one file per extracted popup workflow: SSH host editor, server editor, process context menu, remote start/reboot/shutdown, palette, script editor, script sudo, saved command editor, service creator, and notifications. The platform close-confirmation handlers remain separate.
- `shared/app/layout/process_sampling.rs` owns the existing frame-driven process polling, without changing its cadence.

The shared files use the repository's existing application-module include pattern. They retain private access to application state without widening the API. The former SSH-host editor's early exit still returns before later popups and repaint scheduling for that frame. Identical variants were compared by parsed Rust tokens, allowing formatting and terminal separators to differ. Both workspace targets compiled; screenshots and live behavior were not exercised.
