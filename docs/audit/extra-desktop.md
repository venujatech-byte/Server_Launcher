# Remote desktop follow-up

Paths here are relative to `shared/remote_desktop/` at `fe084b6d`, unless noted.
These are source changes, not evidence of native UI or remote-host behavior. See
the [native verification matrix](../AUDIT-REMOTE.md) for outstanding checks.

## F-710 · maintenance · remote profile editor

At `editor.rs:132–962`, 11 separate profile sections were defined in one file,
including credentials, display, devices and VNC options. Keep common defaults,
switches, password editing and port validation in `editor.rs`. Put each RDP and
VNC section in its own file under `editor/{rdp,vnc}/`; the drive-sharing
confirmation is separate from the devices section. Group the reusable
`ui_kit.rs:33–872` widgets by purpose under `ui_kit/`. The original module
continues to own the same names so callers and the theme remain unchanged.

Source check: expanding the new includes reproduced both files after ignoring
blank lines. Locked all-targets workspace checks passed on Linux and Windows GNU
with existing warnings. No native visual comparison.

## F-711 · maintenance · service manager pages and popups

At `probe.rs:102–256,499–599`, background notifications and the manual
reference page were inline in the service manager. `probe/accordion.rs:15`
repeated a tab selection that the caller had already made. `probe/vnc_dialogs.rs`
mixed three popups, while `probe/action_review.rs:494–530,589–1043` held both
cancellation UI and the worker. Keep the five tabs in `probe/inventory.rs`,
`setup_inventory.rs`, `host_details.rs`, `manual_steps.rs` and `history.rs`,
respectively. Split VNC session, login and stop into named files. The review
still controls approval; `action_cancel.rs`, `action_worker.rs` and
`action_events.rs` now handle confirmation, dispatch and progress separately.

Source check: the Rust syntax trees retained every string and comment, including
command text and control labels. The only omitted literal was a zero for a VNC
port argument the Host Details tab never used. Locked all-targets workspace
checks passed for Linux and Windows GNU with existing warnings. Execution,
cancellation, rescanning, focus and popup visuals still need native checks.
