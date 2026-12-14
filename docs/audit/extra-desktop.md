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
