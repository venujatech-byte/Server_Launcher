# Shared UI file map

These maintainability findings use the 51-commit materaudit checkpoint as the baseline. The edition files still own platform choices. The shared files use the existing Rust `include!` convention; no extra UI layers are needed.

- **F-720 (low):** `shared/ui_kit/settings.rs:105,421` placed the administrator prompt, all eight tab bodies and the delete-logs confirmation inside one 1,288-line file. Keep the window frame, navigation and deferred actions in `settings.rs`. Use `settings/<tab>.rs` for each tab, `settings/sudo_popup.rs` for authentication and `settings/delete_logs_popup.rs` for deletion. The encrypted backup prompt remains in `shared/ui_kit/backup.rs`.
- **F-721 (low):** `shared/adb/cockpit.rs:294,590,3438` combined the dispatch loop, twelve tabs, the Tauri handoff, device operations and photo lightbox in 3,804 lines. Keep dispatch and common UI helpers in `cockpit.rs`. Group each tab under `cockpit/` with a separate `photo_lightbox.rs`, mirror panels and `tauri_handoff.rs`. This is the egui cockpit, not a replacement for the Tauri web view.

Use the [manual acceptance checklist](materaudit-settings.md#manual-visual-acceptance) for native visual and input checks. Verify both Settings navigation widths, the sudo prompt and log-delete cancellation, and each ADB tab, photo preview and mirror-mode switch. Do not infer runtime verification from compiler checks.
