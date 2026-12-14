# Remote Desktop, materaudit (base 2612fe67)

## F-100 | maintenance | divergent desktop transport
At baseline both editions carried complete copies of `remote_desktop/{rdp,vnc,rdp_input,rdp_clipboard,input,framebuffer,recording,windows_keyboard}.rs`. For example, the Windows handler at windows_keyboard.rs:55 uses InputHandle and the Linux crate's unused Windows copy takes a connection instead. The live Windows crate already has richer system-key and clipboard-status handling. Share the desktop implementation and tests once, preserving native Linux clipboard shortcuts and the SSH audio design note. No UI changes. Cargo checks only; native behavior unverified.

## F-101 | high | Windows input ownership diagnostics (UNVERIFIED)
Baseline Windows viewer.rs:895 and :923 transfer modifiers on allocation, not readiness. windows_keyboard.rs:204 falls through on a different foreground window; vnc.rs:170 silently drops disconnected sends. Existing tests cover capture policy, desktop keys, VNC keysyms and RDP scancodes. These are hypotheses, not a diagnosis. The debug-only counters separate egui events, active/failing hooks, lock contention, focus mismatch, non-mapped keys and queue outcomes. They do **not** record typed characters, raw key codes, window IDs, or per-key timestamps. There is no callback I/O. A queued event is not proof of delivery.

Use a debug binary with synthetic data, close earlier instances, and set `$env:SL_RD_KEYLOG='1'` in PowerShell before launching. Open **Logs → Remote Desktop**, filter only `[SL_RD]`, then share those lines plus scenario and observed result. Stop tracing by removing that environment variable and restarting. Do not type or share real credentials during diagnostics.

| Host | System keys | Client | Layout | Exercise | Result |
|---|---|---|---|---|---|
| Windows RDP, Linux xrdp, TigerVNC or x11vnc | on + off | ordinary + elevated test user where authorized | US + non-US / AltGr / IME | Click canvas. Type synthetic ASCII, shifted punctuation, control chord, layout input. Switch focus away/back, try Send keys, then reconnect. Repeat after closing a popup. Observe missing, duplicate or stuck keys. | Not run |

A focused view-only session must not forward input; local text edits must retain keyboard ownership. A native clipboard paste is not a substitute for typing. If system-key capture fails, record whether egui input still works. Report only sanitized counters, OS build and layout.

## F-102 | high | RDP clipboard-image diagnostics (UNVERIFIED)
At base, Windows rdp.rs:416–445 defers the newest offer until ready. At :527 it sends PNG/CF_DIB/CF_DIBV5 and :609 submits a pending response; the format-list acknowledgement itself was ignored. Unix follows the same path. The visible toolbar already has separate RDP and SSH tooltips. A format-list acknowledgement proves neither a later paste request nor successful rendering. Debug traces add no clipboard payload, filename, text or user identifier.

On Windows set `$env:SL_RD_CLIPTRACE='1'` before starting the debug app. On Linux launch it with `SL_RD_CLIPTRACE=1`. Open an authorized disposable Windows RDP host, then an xrdp desktop. Use a small synthetic 3×2 RGB pattern with unequal rows, a transparent PNG, then an over-limit image. Test Both and LocalToRemote; use Off and view-only as negative controls. Copy actual bitmap pixels (not just a file path), focus the viewer, paste into Paint or equivalent, toggle sharing, copy a different image and reconnect. Repeat with an image file. Share only [SL_RD] lines and host/client versions. Disable the flag afterwards. Real Windows/xrdp golden DIB samples of non-sensitive synthetic patterns remain needed; no captured fixture is claimed.

## F-103 | low | preserve Linux repaint behavior
In shared rdp.rs after F-100, the image-progress state could schedule an extra repaint although only Windows viewer.rs draws it. Restrict the progress update and repaint to Windows. No rendering or polling changes and no performance claim.

## F-104 | medium | image preferences ignored unless previously enabled (native behavior UNVERIFIED)
Linux viewer.rs:237 and Windows viewer.rs:235 hard-coded a false fallback when the session had no persisted image setting. Use remote_desktop.clipboard_images (default true) only for native RDP with clipboard sharing already allowed. Keep explicit per-session choices, VNC and the optional X11/SSH bridge opt-in. A profile with clipboard Off remains off. Toggle the existing clipboard toolbar button to override the default for a session; Settings controls new sessions without overrides. This changes the default for existing native RDP profiles whose clipboard directions already allow data but which have no explicit image preference. Pre-existing matching local images may be offered on focus. Disable in Settings before connecting if undesired.

## F-105 | high | input handoff before Windows readiness
In shared/viewer_input.rs (F-101 lines 149, 177), the viewer stopped egui modifier handling both before worker startup and while poll_ready was pending, even if capture failed. Defer that change until the worker explicitly reports success. Keep egui on startup/failure and the existing focus-change/manual retry behavior. Add synthetic checks for modifier ownership, ordinary key mapping, and packet press/release. This repairs a demonstrated state transition, not a confirmed diagnosis of the Windows no-input report. No new hook or capture scope. Native Windows matrix remains UNVERIFIED.

## F-106 | regression coverage | readiness and clipboard policies
At F-105 the owner decision is is_active(), not Option presence. Use a synthetic, hook-free pending/ready/failed channel, with a synthetic Ctrl modifier. A pending or failed worker must leave the egui route available. At F-104 profiles with clipboard Off, explicit X11 bridge, or VNC must never acquire image sharing from the RDP default. Pure fixtures only, compile-checked and not executed.

## F-107 | performance baseline | RDP/VNC (UNVERIFIED)
At base, profile.rs:215 selects Tight, ZRLE, CopyRect, Raw by default. VNC keeps decoders and a pixel buffer across reads, implements Fence/ContinuousUpdates, and uses RGB565 on Fast or Auto at ≤16 bits. The viewer coalesces hover moves and uploads partial texture damage except explicit Full Frame, resizing, initial frames or snapshots. take_updates still allocates patches. tunnel.rs:354 configures direct TCP_NODELAY/keepalive. RDP stage responses are written inline; presentation batches buffered damage for up to 4 ms. The decoder requires a configured OpenH264 path; current default None does not enable AVC. A broken explicit library returns an error. Capability negotiation is not proof of use; record actual active codecs on the target. No speculative tuning or claimed speedup.

Set SL_RD_STATS=1 for a debug client, enable existing live FPS, use a fixed size/client/connection and the same 60-second synthetic workload on both revisions. Skip warmup, reconnect and partial samples. Report OSes, resolution, quality and transport. [SL_RD] fps counts nonempty framebuffer deliveries, not monitor refresh. rx_Bps is RDP PDU payload or VNC counted bytes. Divide update_ms, dirty_pixels and ui_copy_ms by frames when nonzero: update_ms includes all RDP stage processing or VNC rectangle reads + decode (not pure codec time); ui_copy_ms measures framebuffer preparation only, not render/present. No uploads or extra repaint timer. No reports while the viewer never requests frames; absence of a line is not zero. Use OS profiler for whole UI-thread time, and a synchronized recording of a harmless key and remote echo for latency; do not estimate from unrelated frame arrivals. Compare idle visible/minimized CPU separately without tracing. Record 60s median and p95 across comparable runs.

| Scenario | RDP BEFORE / AFTER | VNC BEFORE / AFTER |
|---|---|---|
| Idle | Not run / Not run | Not run / Not run |
| Browser scrolling | Not run / Not run | Not run / Not run |
| 1080p video | Not run / Not run | Not run / Not run |
| Fast typing | Not run / Not run | Not run / Not run |

Native debug clients and authorized hosts required. No build, test, run, real-key or host access was performed here.

## F-108 | integrity / availability | RDP pin file framing
At baseline shared/remote_desktop/trust.rs:188, read_pin trimmed a bounded prefix without rejecting unseen bytes or checking file type. The writer stores exactly 64 hexadecimal characters followed by LF. Keep upper/lowercase and files with no terminator, LF, or CRLF. Reject malformed files as errors, never as new trust. Reject links, reparse points and non-regular files, check the rdp-trust directory before listing/using it and create new Unix stores with mode 0700. Preserve named-temp-file no-clobber and confirmation handling. Compile-check positive and negative fixtures. Native GUI trust/reconnect pending.

This is **not** authenticated storage: a writer with config-directory access can still replace a valid digest, remove files or race a parent-directory change. Migration to a vault or authenticated manifest and validating rollback/deletion remain open. Do not interpret this structural validation as resolving the vault requirement.

## F-109 | maintenance | remove identical viewer code, no UI changes
At F-108, viewer.rs was still 2,782+ lines per crate. The two editions differ in shell, titlebar, viewport/screen geometry, launch options, focus/shortcut order, clipboard interactions and screenshot failure text. Leave each variant in its own edition. Extract the shared update body, identical helpers and fixtures only. A source comparison of both extracted copies matched byte for byte after substituting the same calls at platform boundaries (2,221 lines). No intentional changes to layout, colors, messages or behavior. Verify focus, toolbar hover/auto-hide, clipboard menus, fullscreen, transfer overlays, screenshots, recording and shortcuts on both native clients; screenshots/pixel comparison not run.

## F-110 | maintenance | share existing desktop support UI without changing semantics
At F-109, probe.rs contained two copies of ServerDetection::show; the footer controls differ for manual setup and VNC. Keep each edition's existing controls and all installation actions exactly where supported. The Windows footer accepts but never sets Linux-only outputs. Compare both shared candidates after normalizing include paths and adding those ignored parameters: 857 matching lines. Share only the matching screenshot storage tail (134 lines); retain per-edition clipboard code, save order and errors. The identical 65-line logo loader resolves the original assets relative to each crate manifest. No command, script, preference, design or asset changes. Native screenshot, display fallback and setup dialog comparisons pending.

## F-111 | verification record | desktop-only checkpoints

Counts cover both editions' src/remote_desktop, shared/remote_desktop and shared/config.rs in this series alone. Do not add these totals to another series touching config.rs. Physical Rust lines include comments, tests and whitespace. The non-test estimate uses the audit syntax-tree method.

| Checkpoint | Physical | Estimated non-test |
|---|---:|---:|
| Base 2612fe67 | 45,000 | 36,127 |
| F-100 shared transport | 40,485 | 32,587 |
| F-101–106 input and clipboard | 40,704 | 32,701 |
| F-107 diagnostics | 40,798 | 32,795 |
| F-108 certificate files | 40,873 | 32,848 |
| F-109 shared viewer | 38,720 | 30,806 |
| F-110 shared support dialogs | 37,680 | 29,806 |

**Compile checks only.** For each code checkpoint F-100 through F-110, both commands completed with warnings:

- cargo check --locked --all-targets --workspace (Linux)
- cargo check --locked --all-targets -p server_launcher_windows --target x86_64-pc-windows-gnu (cross-check of Windows edition)

These are not test executions or a claim of clean Clippy. The initial Linux workspace check at F-100 and the final local check at F-110 still reported unused Docker imports. The Windows cross-check still reported existing unused code. The integrated audit records linting separately.

**Visual evidence, not pixel proof.** Comparing F-108 to F-110 with a Rust syntax-tree parser, counting strings, characters, numbers and booleans per edition across each local file plus its shared extraction (excluding include paths), no literals were removed. The viewer retained 889 Linux and 915 Windows literals. The screenshot helpers and logo loaders matched; probe.rs added only the Windows inert false initialization for the unused manual-install output. No runtime comparison, native screenshots, remote OS tests, real clipboard captures or performance claims. All native acceptance remains UNVERIFIED.

## F-209 | high | legacy merge can drop saved desktop credentials
At 4f64267a, shared/app_storage.rs:240–256 preserved a missing profile but not a present profile whose credential reference was omitted. credentials.rs:138 accepts no reference, and app_storage.rs:79–80 retires unreferenced credentials after the save. Preserve an omitted reference only when the SSH identity and the existing canonical, nonempty protocol binding match. Keep explicit incoming references subject to existing validation; never substitute on a changed target. Only legacy merge uses this path, not profile editing. Synthetic fixtures cover matching and changed bindings without accessing a credential store. Native merge and restart still require testing on disposable profiles.

## F-900 | medium | printable ASCII lost in committed IME text

At `7c6739b3`, `shared/remote_desktop/input.rs:100–111` discarded ASCII from both
ordinary text and IME commits. In an isolated reproduction, a four-character
commit containing three ASCII characters and a CJK character produced just
two RDP events / 16 RFB bytes instead of eight events / 64 bytes. The pinned
egui-winit 0.29.1 adapter handles the commit separately from ordinary key/text
pairs (`src/lib.rs:331–366,754–802`). Keep filtering mirrored ASCII in
`Event::Text`, but accept printable ASCII in an explicit commit. No new
capture, hook, logging, focus or IME enablement.

| Stage | Evidence and remaining boundary |
|---|---|
| Ownership | F-105/106 are already present: `viewer_input.rs:182–210` transfers ownership only on readiness. Pending/failure fallback, modifier handoff, ordinary routing with system keys on/off and release mapping passed in isolation. A failed attempt waits for the existing focus/manual retry. |
| Input and transport | The mixed-commit regression, physical ASCII plus ordinary text, focus/capture rejection, queue saturation, RDP UTF-16 press/release and VNC keysyms passed. The same four-character probe now produces all four balanced pairs on each protocol. |
| Diagnostics | F-101's debug-only counters remain opt-in. A queued event is not evidence of remote delivery. The hook foreground guard, native layout conversion, elevated windows and actual hook lifetime were not exercised. |

The disposable Linux harness selected the project's pure Windows branches
without loading Win32 APIs (33 passes), then the non-Windows paths (21 passes,
overlapping tests). It used the pinned encoder, not a server. This fixes
handling **when a commit arrives**, not the general Windows no-input report.
egui-winit 0.29.1 ignores Linux IME events. Native Windows delivery and the
F-101 matrix remain **UNVERIFIED**.

## F-901 | high | held modifier during startup handoff (OPEN, synthetic only)

At `85954e31`, a pending worker leaves egui responsible (F-105).
`input.rs:307–327` represents generic Shift and Ctrl as left-side keys.
When the worker starts, `windows_keyboard.rs:171–180,422–437` queues any
held modifiers **before** signalling readiness. The viewer then calls
`set_native_modifiers(true)` (`viewer_input.rs:182–199`), releasing the old
window state (`input.rs:47–52,292–305`).

A disposable fixture substituted a synthetic held-state predicate and an
in-memory sink, not a live hook. Across RDP and VNC, system keys on and off,
holding **left** Shift or Ctrl produced down, down, up for the same identity
in all eight cases. The worker still tracked the modifier as down, but the
last packet was already up before physical release. In eight right-side
controls, egui's left-side release was necessary: the native worker owned
and later released only the right side. Blanket suppression could leave the
left modifier stuck. This characterizes a possible interleaving; it neither
proves native reproduction nor explains all missing input. No runtime change.

**Native check still required:** on a disposable Windows client, exercise
each side across first focus and reconnect, while readiness is pending,
through a chord after readiness, and on release. Repeat with focus leaving
and returning, a local text edit, View Only, and capture failure or shutdown
before and after readiness. Confirm the remote modifier stays active until
release, the next plain input is unmodified, and no input is forwarded while
disallowed. Use synthetic data and observed behavior only, not a key log.
