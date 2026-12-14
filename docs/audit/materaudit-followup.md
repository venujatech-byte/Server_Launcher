# Source organization and storage follow-up

This patch applies after the 51-commit `materaudit` patch (source checkpoint `fe084b6d`). It moves existing code by responsibility rather than changing layouts or compressing code into fewer lines.

| Entry file | Path | Before | After |
| --- | --- | ---: | ---: |
| Linux app | `server_launcher_rust/src/app.rs` | 6,127 | 1,082 |
| Windows app | `server_launcher_windows/src/app.rs` | 7,854 | 996 |
| Linux popup entry point | `server_launcher_rust/src/modals.rs` | 741 | 47 |
| Windows popup entry point | `server_launcher_windows/src/modals.rs` | 751 | 47 |
| Settings shell | `shared/ui_kit/settings.rs` | 1,288 | 327 |
| ADB egui shell | `shared/adb/cockpit.rs` | 3,804 | 220 |
| Desktop viewer shell | `shared/remote_desktop/viewer.rs` | 2,221 | 165 |
| Remote setup plan | `shared/remote_desktop/setup/plan.rs` | 3,587 | 276 |
| Storage entry point | `shared/app_storage.rs` | 538 | 193 |
| Vault entry point | `shared/vault.rs` | 417 | 261 |

Most of the difference in individual files is code moved into named modules. Across this follow-up the Rust diff is +32,100/−34,275 (net -2,175). The shared and edition web asset paths have +4,510/−12,382 text lines after consolidating and splitting the original web trees; binary font and icon copies are excluded from these line totals.

- Main frame, workspace, popup and support source map: [app organization](app-organization.md).
- Settings and both ADB frontends, including Tauri's modular web tab renderers: [page organization](page-organization.md).
- Remote desktop profile editor, viewer menus and dialogs, setup plans and fixtures: [desktop follow-up](extra-desktop.md). The outbound image gate now follows View Only; no native clipboard test was performed.
- Native credential provider, explicit OS key wrapping, encrypted rollback and no-clobber readable export: [storage findings](materaudit-storage.md). Readable JSON is still plaintext. The new vault operations are backend primitives; active settings migration, app lock, user-facing encrypted restore and automatic rotation are not enabled.

The validation scope is a clean Git replay, locked all-targets workspace Cargo check and Clippy on Linux and Windows GNU, actionlint, shell syntax, and offline web fixtures. These do not substitute for native UI, operating-system credential-store, clipboard, device or packaging tests. No Cargo build, Cargo test, Cargo run, device connection or live migration was performed.
