# Native desktop verification gates

Audited revision: `d92ed081ea131f9c30be8b77794739a6d4d4d948` plus the
test-only F-760 change. Nothing in this document claims a native pass.

| Gate | What is established | What still needs native evidence |
| --- | --- | --- |
| Keyboard | Both routes and their existing fixtures compile. The archived Ubuntu smoke check at `8ec3a0d` stopped at the X.224 and RFB banners before login. | Run the exact Windows and Linux clients against disposable Windows RDP, xrdp and TigerVNC or x11vnc hosts. On Windows compare System Keys on/off, layouts (including AltGr/IME), a held modifier while a capture hook starts, focus changes, and View Only. Check actual text, shortcuts, and releases at the remote desktop, not just queue or hook counters. |
| Clipboard images | The in-process protocol fixtures exercise replies for PNG, CF_DIB and CF_DIBV5. F-760 adds header and pixel-byte assertions independent of the application's DIB decoder. | Paste known synthetic bitmap content between both clients and the two RDP server implementations. Use different rows, odd image width and nonuniform alpha. Check send/receive directions, View Only, toggle and reconnect. Keep real-format fixture captures separate from locally constructed bytes. |
| Existing credentials | Source and all-targets checks cover compatibility logic; the native credential APIs were not called here. | Create pre-follow-up disposable profiles with synthetic SSH, RDP and VNC secrets on each OS. Upgrade under the same OS account. Connect after restart and verify unchanged credentials, passphrase/agent paths, imports and cancellation. Test absent/locked OS stores separately. Never copy a real user's credential data into a fixture. |
| Pixel parity | Source comparisons established unchanged strings and control values where recorded, not pixel parity. | Compare current and reference binaries on the **same** OS with matching display scale, resolution, backend, fonts, theme, window size and profile. Test every affected tab and popup with deterministic state. Compare equal-sized screenshots by changed pixels; map any dynamic regions to a documented exclusion or capture at the same state. Do not compare Windows pixels to Linux pixels. |
| CPU and FPS | No paired measurements; the viewer's FPS counter measures presented remote update batches, not monitor or presentation FPS. | On each native client, repeat the same warmed-up idle, scrolling, video and typing workloads using both binaries on the same host, resolution and codec. Record client CPU, update-batch rates, texture uploads and, separately, screen presentation/latency with appropriate native tools. Include minimized and visible idle. Record measurement windows, OS/build and codec, and preserve labeled baseline/candidate results. |

The available release tag `v0.1.315` and fetched `origin/materaudit` do not
contain this audit revision. Neither can verify it. A Windows target check on
Linux verifies compilation, not a Windows GUI, OS hooks, DPAPI or RDP runs.
Use an authorized native Windows and Linux environment and binaries built
from the exact revisions, or verified binaries supplied by the maintainer.
No binaries were built, apps launched, remote hosts accessed or test fixtures
executed in this pass.

## Minimum setup

Use two authorized desktop VMs on an isolated network: Windows with RDP and
Linux with X11, xrdp and a separate TigerVNC session. Install the matching
Server Launcher edition on each. Use separate synthetic accounts for source
and destination tests; keep RDP and VNC off the public internet. Add a Wayland
client only when signing off that display backend. Use interactive foreground
windows for the key-capture check: Windows ignores keyboard events flagged as
injected in the native hook. A SendInput automation pass is not proof of hook
delivery. Use physical input or VM-console input verified as non-injected.

For performance, warm up each matching configuration and collect three
60-second samples per scenario with matched binary build profiles. For
release measurements leave trace logging off; debug traces are for diagnosis
only. CPU can be derived from the process's
cumulative CPU-time delta divided by wall-clock time (100% equals one busy
logical core) using Windows process timings or Linux procfs. Keep this
separate from remote update batches, texture upload counts and measured
presentation. Collect sample lengths and report the median and range; never
fill missing samples with zero.

For each gate identify baseline and candidate revisions and record binary
SHA-256, client/host OS builds, settings and test case. Keep sanitized logs,
same-state pixel captures, and paired CPU/FPS summaries. Do not aggregate
different clients or server codecs. Logs without the matching revisions and
host evidence, or logs that record only packets/counters rather than a visible
result, do not close these gates. Current permission allows compile checks,
not creating native binaries; an approved build on these disposable VMs or
the corresponding verified prebuilt binaries is required.

## F-760 · test evidence · independent DIB payload expectations

At `shared/remote_desktop/rdp_clipboard/tests.rs:178`, the existing format
test decoded both responses with the same project's codec. A matching
serializer and decoder could hide a common orientation, padding or
channel-order error. Keep the separate round trip and add byte expectations
for bottom-up BGR with row padding (CF_DIB), and top-down BGRA with alpha masks
(CF_DIBV5). These are synthetic expectations, not bytes captured from Windows.
See Microsoft's [BITMAPINFOHEADER](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapinfoheader)
and [BITMAPV5HEADER](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapv5header)
documentation for the structure and row ordering.

**Status:** Linux and Windows GNU locked all-targets workspace Cargo checks
passed with existing warnings. The fixture was compiled, not executed.

## Candidate only · Windows modifier handoff

At `windows_keyboard.rs:173–177`, the hook synchronizes currently held
modifiers before it reports readiness. At `viewer_input.rs:197–198`, the
viewer only then calls `Capture::set_native_modifiers`, which releases any
fallback-owned keys before giving up ownership. If Ctrl was already sent by
the fallback, the ordering permits a native Ctrl press followed by the
fallback release. Whether this explains any user's symptom remains
**UNVERIFIED**. Observe a held Ctrl or Shift over the transition in a native
session before changing ownership coordination; existing on/off and ordinary
typing fixtures do not observe native presses across the transition.

See the [remote desktop test plan](../remote-desktop/TESTING.md) and
[audit traces](../AUDIT-REMOTE.md) for the setup and existing opt-in logging.
Collect only sanitized diagnostics from disposable profiles and workloads.
