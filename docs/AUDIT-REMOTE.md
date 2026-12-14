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
