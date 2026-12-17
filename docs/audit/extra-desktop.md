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

## F-716 · medium · image sender not updated when View Only changes

**Source evidence after F-713:** `viewer/launch.rs:151` enabled the image
reader only for sharing, outbound permission and interactive mode. Both
native clipboard menus recomputed this after changing image sharing.
`viewer/toolbar.rs:316` changed View Only without notifying that worker.
Starting view-only then allowing control left the reader disabled; the
reverse left image acquisition enabled, although the viewer's dispatch
check already blocked forwarding. This is not a confirmed explanation for
all reports of missing RDP images.

Use the same outbound decision at startup, on the existing image toggle and
on View Only transitions. Retain receive policy, sender direction, explicit
X11 selection, focus checks, dispatch guards and all captions as before.

Locked all-targets workspace checks passed with existing warnings for Linux
and Windows GNU, including a new synthetic view-only and direction fixture.
It was compiled, not executed.

**Native status: UNVERIFIED.** In a disposable RDP session with image sharing
already enabled and outbound access allowed, start in View Only. Switch it
off, copy a new synthetic image and try pasting remotely. Repeat with View
Only on (new image must not be offered), then off again with a different
image. Repeat with sharing off and with receive-only permission; neither may
send. Use fresh images to avoid mistaking deduplication for an access failure.

## Line and source checks

Physical Rust lines across both native `src/remote_desktop/` directories plus
`shared/remote_desktop/`, including tests, blank lines and comments:

| Checkpoint | Lines | Change |
| --- | ---: | ---: |
| fe084b6d | 37,047 | |
| F-710 | 37,050 | +3 |
| F-711 | 37,074 | +24 |
| F-712 | 37,171 | +97 |
| F-713 | 36,779 | −392 |
| F-714 | 36,873 | +94 |
| F-715 | 36,882 | +9 |
| F-716 | 36,902 | +20 |

Net: 145 fewer lines. A source comparison of each edition plus shared files
preserved all comments and all distinct string literals apart from include
paths. Only the duplicated set of 14 shortcut labels changed frequency.
This is not a screenshot comparison or proof of live RDP/VNC behavior.

## Under-icon clipboard image activity

Both desktop editions use the existing Windows under-icon popup layout. RDP
receiving follows actual image requests. Sending is shown only for a successful
image-format data reply being written to the RDP stream, not for an offer,
text or a failed response. "Image sent to remote" reports a successful write,
not a successful paste. "Image copied to this PC" follows a confirmed OS
clipboard write in the current session. The existing optional SSH/X11 bridge
reports its image transfer state through the same renderer; its commands,
capture policy and timeouts are unchanged. Plain VNC text does not acquire
image support. Existing window/viewer and host trust behavior is unchanged.

Locked offline isolated fixtures passed 35 cases, including the shipped egui
popup and image protocol/property fixtures, sending and receiving, direction
permission, expiry and stale-session suppression. This is not a live RDP,
VNC image, OS clipboard, pointer pass-through or native Windows result.

## F-927 · clipboard progress · native Linux boundary fixture

At `8e92dfec` both clipboard menus call the same popup renderer; the existing
isolated popup and protocol fixtures do not exercise an OS clipboard. Add an
ignored Linux test for the actual clipboard worker and an independent X11 client.
It compares distinct 2×2 RGBA PNGs in each direction and checks that the local
clipboard write supplies exactly one success receipt, without sending the image
back. This is a local, test-only boundary fixture, not RDP/VNC or Windows testing.

Run only on a disposable Linux system with `xvfb-run`, `xauth`, `xclip` and
`timeout`. This starts a fresh authenticated display with TCP disabled:

```sh
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET xvfb-run -a -s '-nolisten tcp' sh -c '
  SL_RD_DISPOSABLE_X11="$DISPLAY" cargo test --locked -p server_launcher \
    transfers_synthetic_image_between_native_worker -- --ignored --test-threads=1'
```

**Native status: not run.** This cloud environment refused both filesystem and
abstract Unix-domain server binds (EPERM); private Xvfb could not start. The
fixture must not be run against a real desktop. Actual RDP/X11-SSH/VNC image
progress and native Windows keyboard or clipboard behavior remain unverified.
