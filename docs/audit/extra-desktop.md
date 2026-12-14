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

## F-712 · maintenance · viewer pages, menus and overlays

At `viewer.rs:320–1970`, one update method mixed the RDP certificate prompt,
direct VNC warning, remote frame synchronization, toolbar, file transfer, retry
and canvas. Keep the rendering sequence in `viewer.rs`. Move the distinct
views to `viewer/`, giving the toolbar menus their own files. Preserve the
single snapshot of transport state per frame. Keep the differing native window,
capture, screenshot and clipboard policies in their respective editions.
The two Send Keys surfaces at lines 271 and 1246 have the same shortcut table
but different click handling. Share the table, not the handlers. The RDP and
VNC size menus intentionally differ.

Source check: both 14-entry shortcut arrays had the same labels, order and key
sequences. The only viewer string-count difference was removing that duplicate
table. The 2,221-line file now has 163 lines, with 17 focused files alongside
the existing input handler. Locked all-targets workspace checks passed on Linux
and Windows GNU with existing warnings. No native keyboard, image-clipboard,
transfer, frame-timing or pixel-parity claim.

## F-713 · maintenance · native viewer boundary

In each `src/remote_desktop/viewer.rs:3`, launch configuration and viewer state
were nearly identical, as was the screenshot result popup at Linux line 384
and Windows line 385. Extract only matching code to `viewer/launch.rs` and
`viewer/screenshot_result.rs`. A native state record holds clipboard ownership
and, on the Linux edition only, custom titlebar data. The decoration choice and
screenshot error messages remain edition-specific. Keep each edition's menu in
its own `src/remote_desktop/viewer/clipboard_menu.rs` because progress, resend
and enable conditions differ.

Source check: normalized entry and screenshot blocks matched byte for byte
across editions after isolating those native differences. The syntax-tree
literal multisets were unchanged for Linux (902) and Windows (928) relative
to F-712, excluding include paths. Both locked all-targets workspace checks
passed with existing warnings. Native clipboard ownership, window decorations
and screenshots remain unverified.

## F-714 · maintenance · setup action planning

`setup/plan.rs:110–1020` dispatched installation, session, audio, package
repository and service operations in one method, followed by platform helpers
and 1,531 lines of fixtures. Keep the guards and dispatch order in that file.
Move each operation's steps under `setup/plan/` and group its existing tests
by responsibility in `setup/plan/tests/`. Preserve command strings, approval
conditions, operator warnings and the original test namespace.

The dispatcher file shrank from 3,587 to 276 lines; this is a split, not a
3,311-line deletion. Source comparison retained the plan branch bodies
(except tail-return syntax), all 4,310 setup literals, the test bodies and
comments. Both locked workspace checks passed with existing warnings.
No install, uninstall or service command was executed.

## F-715 · maintenance · setup responsibilities

At `setup/model.rs:308–757`, `exec.rs:104–375` and `registry.rs:81–548`,
inventory parsing, removal previews and target validation were mixed with
their callers and fixtures. Keep each module's public entry points; extract
its helpers and tests under matching directory names. Separate ownership
package rules and warnings, manual removal and legacy instructions. Attach
the existing SLD/1 parser documentation to the parser rather than unrelated
XFCE helpers. Leave embedded installation scripts in their original locations.

The only setup literal changes since F-714 were seven test-only relative paths
that now resolve to the same registry JSON. Locked workspace checks passed on
Linux and Windows GNU with existing warnings. Host commands were not run.
