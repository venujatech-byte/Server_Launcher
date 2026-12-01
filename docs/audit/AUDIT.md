# RDP, VNC and Service Manager audit

## Summary

1. **Executed** — Baseline Linux `cargo check --locked --all-targets` passed with five warnings at `9bb1ba7`; the follow-up check passed at `9043cfb` without warnings.
2. **Executed** — Baseline formatting check exited 1 with 30,323 diagnostic lines; formatting remains unverified after scoped follow-up changes.
3. **Static only** — RDP and VNC connection, input, resize, reconnect and tunneling have implementation paths. Their live baseline remains unverified.
4. **Static only** — Baseline TigerVNC uninstall command chaining was rejected; the current plan uses a fixed APT remove command, with VM verification still open.
5. **Static only** — Baseline uninstall included purge/autoremove; current removal plans do not request either operation.
6. **Static only** — Baseline Windows OS dispatch was missing; OS-first Windows inventory and Linux distro profiles are now implemented, with runtime coverage still open.
7. **Static only** — Audio has client channel and playback wiring. The reported silence has an unresolved runtime cause.
8. **Static only** — RDP picker-based file transfer is wired. Normal OS file-list clipboard integration is absent from the inspected path.
9. **Static only** — Baseline exposure action was a dead control and the SSH streaming helper had no callers; both were removed in follow-up code.
10. **Not executed** — Live session, destructive VM, theme/DPI and performance baselines remain open.

## Method and limits

**Executed** — The checked-out branch was `vnc/rdp` at `9bb1ba72471faf2b888ff2b07c7ebf58e9dc6300`. Merge-base with `fix/ui-alignment` is `abc7e73b44870fd6830cab9305ec3c0c667bd281`. The range contains 424 commits and changes 151 files with 75,144 additions and 7,253 deletions. The appendix maps commits to their subject and changed paths delimit the focus. The primary client is `server_launcher_rust`. The separate Windows crate is within the branch delta and has limited static review here.

**Executed** — The designated compile PC had the same product revision and no tracked edits in the Rust crate. Ran `cargo fmt --check` and `cargo check --locked --all-targets` there. Cargo finished in 12.10 seconds on an existing cache. Warnings point to unused imports `Receiver` and `Duration` in `src/remote.rs:236–237`, unused parameter `protocol` in `src/remote_desktop/probe.rs:3109`, and unused functions at `src/remote.rs:228,348`. Local `bash -n src/remote_desktop/setup/scripts/detect.sh` passed. Dash was absent.

**Static only** — Sources included README lines 62–150, repository design and verification notes under [remote-desktop](../remote-desktop/), product source and CI configuration. The original individual feature prompts were unavailable. Prior smoke checks in existing documents are historical evidence and were not rerun. The configured Gemini planner was unavailable in this session.

| Check or matrix | Evidence status | Result or constraint |
|---|---|---|
| Debug and release builds, Clippy, cargo test | Not executed | Workspace compilation rule limits execution to cargo check. All-targets checking compiled test targets. |
| Remote `cargo check --locked --all-targets` | Executed | Fetched product code through `385aec4`, then synced docs-only commit `916d24c`; both `server_launcher_rust` and `server_launcher_windows` passed all-targets checks on the Linux compile PC without warnings. This compiles test targets but does not execute them. The remote worktree contained unrelated untracked `.venv/` and `ui_debug.py`, which were left untouched. |
| Old and new JSON | Static only | `profile.rs:238–303` contains legacy security, missing fields, port provenance, legacy host and credential serialization fixtures. No round-trip was executed. |
| Ubuntu, Debian, Fedora, Rocky, openSUSE, Arch and Alpine inventory script (empty containers) | Executed, shell only | Ran `podman run --rm -i IMAGE sh -s < server_launcher_rust/src/remote_desktop/setup/scripts/detect.sh`. All seven emitted the expected `os_id` and package manager; minimal images reported missing `ss` without failing. Ubuntu/Debian/Fedora/Rocky/openSUSE reported `init=unknown`; Arch/Alpine reported `init=other` because these containers do not run their host init. This did not exercise SSH transport or the Rust parser. |
| OS-first package-manager selection | Executed, shell fixtures | At `a0f16d9`, the inventory script returned the expected managers for Ubuntu, Debian, Fedora, Rocky, Arch and Alpine. An OS-release fixture with `ID=linuxmint`, `ID_LIKE="ubuntu debian"` selected APT; an unsupported Gentoo-like identity returned `unknown` even though apt-get was present. |
| Installed-package scan | Executed, disposable container | In openSUSE Leap 16, installed `xrdp` and `xorg-x11-Xvnc` with Zypper inside a disposable container. The script reported both installed with versions `0.9.26-bp160.2.1` and `1.15.0-160000.4.1`. No services started; the container had no running init system. This was a scan fixture, not an action-matrix test. |
| Missing-sudo inventory | Executed, shell only | Ran the script as UID 65534 in disposable Debian 13, Ubuntu 24.04, Alpine 3.23 and openSUSE Leap 16 containers. It completed successfully, emitted `sudo_available=0` and `passwordless_sudo=0`, and retained the correct package manager. No services or packages were installed. |
| OpenRC service detection | Executed, disposable Alpine 3.23 container | Ran both client inventory scripts in auto-removed OpenRC containers. The Windows-client scan emitted `os_id=alpine`, `init=openrc`, `package_manager=apk`; with no xrdp service it reported `unit_present=0`, `unit_active=0`, `unit_enabled=0`. After registering a dummy stopped `xrdp` service in the container runlevel, it reported `unit_present=1`, `unit_active=0`, `unit_enabled=1` while package `installed=0`. The dummy service was not started. This exercises inventory output only, not xrdp package or action behavior. |
| Rust scan/parser over SSH, installed/stopped/running/manual/both and sudo permutations | Not executed | Container runs invoked the shell script directly as root in empty containers. No disposable SSH server was started, and package/action state permutations were not exercised. |
| Windows OpenSSH scan and Windows RDP control | Not executed | No disposable Windows server available. |
| Linux action permutations | Not executed | Elevated `virsh list --all` succeeded and returned no guests; the unprivileged command cannot access its read-only runtime directory. Install/start/restart/stop/update/uninstall, purge, restriction, password, auth, lock contention and cancel remain unverified because no disposable VM is configured. |
| xrdp, TigerVNC and mock sessions | Not executed | No test binary or authorized live fixture available. No real server inventory or mutation was requested or run. |
| UI and client matrix | Not executed | No instrumented GUI session. The screenshot helper failed with `import: unable to open X server :0`; this environment has no active X display. All eight themes, two light themes, Nocturnal Command and another dark theme, narrow dimensions, 150% and 200% scale, Esc, modal stacking, scroll and focus traversal remain open. Linux X11, native Wayland, and Windows interop remain open. macOS shipping status and runtime were unverified. |
| Dead dependency scanners, binary size and packaging output | Not executed | No extra tools installed for the audit. No equivalent builds or packaging output inspected. |
| CI compile checks | Executed | Workflow `46271061653` at `df45eee` passed Linux plus Windows-target checks for both `server_launcher_rust` and `server_launcher_windows`. Earlier successful runs include `46269954365`, `46269347994`, `46268774685`, `46265997567`, `46251030472`, `46252669234` and `46252870698`. CI checks compile targets; they do not execute unit tests or runtime matrices. |

## Feature Truth Table

This table records the pre-remediation audit baseline. Current code changes and
remaining runtime gates are listed in “Remediation progress after the audit.”

References below are relative to `server_launcher_rust` unless specified. **Unknown** means that the implementation or availability was inspected without validating behavior against a target. Conditional means a profile, session, server capability or platform gates reachability. Related options of a single control share a row.

| Feature | UI | Promised by | Implemented? | Reachable? | Tested | Works? | Notes |
|---|---|---|---|---|---|---|---|
| SSH port | Edit Remote PC → SSH | Host editor | Yes | Conditional | Static only | Unknown | `src/modals.rs:2166`.  |
| SSH username | Edit Remote PC → SSH | Host editor | Yes | Conditional | Static only | Unknown | `src/modals.rs:2166`.  |
| Private key path | Edit Remote PC → SSH | Host editor | Yes | Conditional | Static only | Unknown | `src/modals.rs:2166`.  |
| Browse private key | Edit Remote PC → SSH | Host editor | Yes | Conditional | Static only | Unknown | `src/modals.rs:2166`.  |
| SSH password | Edit Remote PC → SSH | Host editor | Yes | Conditional | Static only | Unknown | `src/modals.rs:2166`.  |
| Show/hide SSH password | Edit Remote PC → SSH | Host editor | Yes | Conditional | Static only | Unknown | `src/modals.rs:2166`.  |
| Use SSH agent | Edit Remote PC → SSH | Host editor | Yes | Conditional | Static only | Unknown | `src/modals.rs:2166`.  |
| Enable RDP | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| RDP port | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Username | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Same username as SSH | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Domain | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Password | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Show/hide password | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Forget saved password | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Security Auto/NLA/TLS | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| RD Gateway | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Tunnel via SSH | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Disable SSH tunnel | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Auto-reconnect | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Texture filtering | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Texture upload | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Color profile | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Initial scaling | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Resolution Fit/Fixed/Match | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Width | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Height | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Two remote monitors | RDP profile | README 64–83 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:105–420`.  |
| Keyboard layout | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Clipboard direction | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Audio output | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`. C2. Static and dynamic RDPSND attach for local playback. |
| Share microphone | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| View only | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Left-handed mouse | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Disable smooth scrolling | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Add folder | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Allow remote changes | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Remove folder | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Wallpaper | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Font smoothing | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Animations | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Themes | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Administrative session | RDP input/devices | README 69–132 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:419–605`.  |
| Enable VNC | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Port/display | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Username | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Password | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Show/hide password | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Forget saved password | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Tunnel via SSH | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Quality | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Color depth | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Clipboard direction | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Scaling | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| View only | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Auto-reconnect | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Shared session | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Close on failure | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Remote cursor | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Disable smooth scrolling | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Encoding selection | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| Move encoding up | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`.  |
| TCP user timeout | VNC profile | README 84–138 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/editor.rs:607–906`. Direct Linux only. |
| Default quality | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Default clipboard | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Default scaling | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Default reconnect | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Host-key shortcuts | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Clipboard image limit | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Unencrypted VNC warning | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Screenshot folder | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Recording folder | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| FFmpeg path | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Recording FPS | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Recording format | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Copy screenshots to clipboard by default | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| OpenH264 path | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Review saved certificates | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Remove certificate | Settings → Remote Desktop | README 69–108 | Yes | Conditional | Static only | Unknown | `src/config.rs:211–253`.  |
| Open RDP | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Open VNC | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Edit protocol settings | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Scaling Fit/Native/Fill | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Fullscreen | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Statistics | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Resize to fit | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Resolution presets | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Monitor selection | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Screenshot | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Open file | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Show in folder | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Dismiss capture result | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Start recording | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Pause/resume recording | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Stop recording | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Always on top | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Send keys | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Function keys | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| View only | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Disconnect | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Retry | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Cancel retry | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Edit settings after failure | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Use SSH tunnel on direct warning | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Continue directly | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Cancel direct connection | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Password prompt | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Certificate accept once/always/reject | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Drop files to upload | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Cancel upload | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Unknown | `src/remote_desktop/viewer.rs:1200–1995`.  |
| Receive clipboard files | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Partly | `src/remote_desktop/viewer.rs:1200–1995`. C1. Explicit download path. Live transfer unverified. |
| Offer clipboard files | GUI menu / viewer | README 64–108 | Yes | Conditional | Static only | Partly | `src/remote_desktop/viewer.rs:1200–1995`. C1. Explicit picker path only. Live transfer unverified. |
| Scan | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Scan again | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Status | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Host details | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Manual steps | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Expand scan errors | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Copy command | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Copy all | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Test Connection | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`. Probe checks handshake. Authentication is not established by this test. |
| Install xrdp | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Start xrdp | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Stop xrdp | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Restart xrdp | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Enable at boot | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Update xrdp | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Uninstall xrdp | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Install TigerVNC | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Update TigerVNC | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Start VNC | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Stop VNC | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Restart VNC | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Test VNC login | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`. Separate VNC authentication path via SSH tunnel. |
| Limit to localhost | Service Manager | SERVICE_MANAGER.md / current UI | No | Conditional | Static only | No | `src/remote_desktop/probe.rs:385–1515`. U1. Planner rejects the action. |
| Action history | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Restore prior service state | Service Manager | SERVICE_MANAGER.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:385–1515`.  |
| Display number | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Session resolution | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Custom resolution | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Session color depth | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Allow network connections | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Copy command preview | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| VNC password for login test | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`. Input for the client authentication test. |
| Show/hide VNC password | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Review sudo password | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Run approved action | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Cancel approval | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Unknown | `src/remote_desktop/probe.rs:1558–2660`.  |
| Cancel after step | Service action dialogs | SERVICE_MANAGER_ROADMAP.md / current UI | Yes | Conditional | Static only | Partly | `src/remote_desktop/probe.rs:1558–2660`. S3. Checks the flag between steps. |
| Set VNC server password | Manual SSH instructions | Audit brief / handoff | Manual only | Via instructions | Static only | Unknown | No automated setter identified in `probe.rs`. Test login takes an existing password. |
| Set xrdp account password | Outside Service Manager | Audit brief | No | No | Static only | No | No password setter in fixed intents in `setup/plan.rs:5–17`. |
| Windows server scan | Service scan | Audit brief | No | Generic scan button | Static only | No | O1. |
| Dedicated remote-desktop command palette entry | Command palette | Audit brief | Not identified | Unknown | Static only | Unknown | `src/app.rs:3587` dispatches the generic palette. Full reachability was not verified. |

## Known issues and root causes at the audit baseline

- **Audio (C2, Static only, Hypothesis for the reported failure).** The RDP connector enables playback for the Local setting and adds static and dynamic RDPSND channels. The shared native CPAL backend provides formats, selects formats and receives wave frames. The client code thus contains a playback backend. Server module installation, remote sound server, negotiation, decoder behavior, output stream creation and actual playback were unverified. The Windows control would separate client and xrdp-specific failures. No VNC audio control was identified.
- **File clipboard (C1, Static only, Confirmed scope).** The backend advertises stream-file capability, identifies the FILE_LIST format and handles file contents requests and responses. The viewer offers an explicit local picker and remote download action subject to clipboard direction. The focused clipboard path handles text/images, without normal file-list copy/paste integration. xrdp version capability and Windows interop remain unverified.
- **Scan (O1/O2, Static only, Confirmed dispatch and coverage gaps).** The script already reads `ID`, `ID_LIKE` and `VERSION_ID`, but SSH always invokes POSIX `sh -c`. Scan and automation have separate limits. Detection includes RPM, systemd, optional sudo and listener fallbacks. Package recognition is narrower than package-manager detection. BusyBox commands, locale, SELinux and missing-tool behavior need fixtures. The Ubuntu/Debian-only symptom is established for automation, with no equivalent proof for all scan results.
- **Uninstall (S1/S2/S3, Static only).** TigerVNC rejection is deterministic at command validation. Actual VM command output is unavailable because the package command was never sent. xrdp separately requires installed packages and both units before building a stop/remove plan. The reported xrdp failure remains a hypothesis pending VM evidence.
- **Dead code and UI (D1/U1/U2, Static only).** The compiler independently identifies the unused streaming functions. Action-plan allow attributes are stale because the planner has live consumers. The exposure action and hardcoded widget colors have concrete source evidence. The visual matrix remains open.

### Remediation progress after the audit

Implementation status after the audit:

| IDs | Code state | Remaining work |
|---|---|---|
| S1, S2 | Both client editions use a fixed, APT lock-aware removal of only `tigervnc-standalone-server`; the Windows client refuses removal with active listeners/processes or unknown service state. Neither plan purges configuration or runs autoremove. Remote all-targets checks passed for both crates at `385aec4`. | Disposable VM verification of active-session refusal and preserved packages. |
| S3 | Commits `9a8aacc` and `9043cfb` fix the primary client. `385aec4` brings the Windows client's xrdp uninstall into the same stop/disable/remove order, requires known service/process state, and names listener PID/owner in the approval warning. Both crates passed remote all-targets checks. | Run action and destructive service/package checks on disposable systemd/OpenRC VMs; confirm exact failure output and fresh post-removal state. Cargo tests remain unexecuted. |
| U3 | Commits `8b31e51` and `284dc50` add gated install paths in the primary client; `e1e15eb` adds automatic or manual fallback actions in the Windows client and gates VNC session controls until installed. `ae3bca9` fixes its compiled regression fixture; `a96dbe3` adds OS-aware manual package hints for recognized distro families, `ID_LIKE` derivatives, Alpine/APK and Windows. Remote all-targets checks passed for both crates. | Screenshot and keyboard verification remain unexecuted. Windows-client automated package actions remain narrower than the primary client. |
| U1 | The primary client routes the exposure warning to manual steps. `df45eee` applies the same behavior in the Windows client, removes the unreachable localhost action, deletes the unused boot-enable intent and clears stale dead-code suppressions. Remote all-targets checks and CI workflow `46271061653` passed for both crates. | Exposure-warning click behavior still needs GUI verification. |
| O1 | OS-first scan dispatch and Windows inventory implemented. | Windows OpenSSH runtime and edition/policy matrix not executed. Windows automation remains limited to reviewed installed-service controls. |
| C1 | Explicit top-center download and upload prompts are implemented. `clipboard_sync.rs` reads the OS clipboard file list through the existing dependency. | Platform-specific runtime behavior and Windows/xrdp transfer matrix remain unverified. |
| C2 | Both clients expose RDPSND negotiation status, detect PulseAudio/PipeWire, and offer the matching APT xrdp session-module action when a repository candidate exists. VNC Host Details shows the detected sound server and explicitly states that RFB carries no audio; it has no unused audio install action. | Audible output remains unverified; xrdp module automation is APT-only. Windows-target and xrdp server controls remain runtime checks. |
| O2 | Both clients identify the detected OS; the primary client uses OS ID/ID_LIKE profiles and the Windows client includes distro-specific manual package hints plus Alpine OpenRC/APK inventory. Unsupported IDs receive identity-specific manual-only guidance without guessed commands. | Additional automated profiles, full init-system parity in the Windows client, and VM action validation remain; this is not proof of automated all-distro support. |
| U2 | Shared controls use active theme colors. | Required theme, DPI, focus and modal screenshots remain unexecuted. |
| D1 | Unused SSH streaming helpers and obsolete suppressions were removed. | The original audit's remaining dead-code/dependency inventories are still static-only. |
| T1, T2 | README and service docs now match the install/manual fallback behavior; package-plan fixtures and compile CI are present. Workflow `46265997567` passed all three Linux/Windows crate targets at `284dc50`; remote all-targets checks passed through the same code revision. Cargo tests, Clippy, formatting baseline and packaging checks remain unexecuted under workspace constraints. |
| T3 | Static inspection confirms Python config rewrites can erase Rust-only remote desktop settings. Python is out of scope; keep the warning and avoid sharing a writable config until separately fixed. |

These are source-state observations, not proof of runtime behavior. The
`ID_LIKE` regression is compiled by remote `cargo check --all-targets` but was
not executed.

## Findings recorded at the audit baseline

Severity is ranked by user impact. Effort S is under an hour, M under a day and L more than a day. Confirmed here can mean an implementation property established statically.

| ID | Title | Sev | Type | Evidence and root cause | Impact | Proposed fix and Ponytail rung | Effort | Risk | Depends on | Recommended action |
|---|---|---|---|---|---|---|---|---|---|---|
| S1 | TigerVNC uninstall stops at command validation | High | Bug | Static only, Confirmed. `setup/plan.rs:105–119` produces an argument `&&`. `setup/exec.rs:156–195` rejects it with “The approved plan contains unsupported command syntax.” Approval rendering and execution use this same validator. | Uninstall cannot reach APT. | **Reuse** the one-command plan steps for stop, disable where applicable, removal and verification. Cheaper option is **Delete** the automated button and retain reviewed manual instructions. | M | High, session loss and package changes | S2, disposable VM | Fix now |
| S2 | TigerVNC uninstall silently includes autoremove | High | Security | Static only, Confirmed plan contents. `setup/plan.rs:110–119` chains purge and global autoremove, while effect text only describes purge. S1 currently blocks execution. | A naïve repair could permit wider package removal and discard package configuration. | **Delete** implicit purge/autoremove and default to targeted remove. Require separate explicit opt-ins if retained. | M | High, dependency removal | S1 | Fix now |
| U1 | Limit-to-localhost control cannot apply its action | High | Dead code | Static only, Confirmed. `probe.rs:1282–1284` requests the intent. `setup/plan.rs:122–124,234–236` refuses it for both protocols. | Exposed services stay exposed after an apparent remediation action. | **Reuse** the manual steps link and describe the action accordingly. Automating bind changes needs separate VM verification. | S | Medium, users rely on the warning | None | Fix now |
| O1 | Windows OpenSSH has no OS dispatch | High | Missing | Static only, Confirmed. `setup/detect.rs:6–23` runs a POSIX script before identifying the platform. Inventory script uses Linux paths and tools. No Windows profile is selected. | Default Windows SSH shells cannot return Windows service inventory. | **Native** OS probe and detect-only PowerShell inventory if approved. Cheaper interim option is an explicit unsupported result with instructions. | L | Medium, mislabeling enabled or exposed servers | O2 | Fix later |
| C2 | Audio failure is invisible at session level | High | Bug | Static only, Confirmed visibility gap and Hypothesis for silence. `rdp.rs:64–118,306–336,1557–1559` wires CPAL and RDPSND, while the wrapper exposes no viewer playback status. | Users cannot tell absent server audio from output or negotiation trouble. | **Delete** the exposed playback option temporarily if reliability is required now. To retain it, **Reuse** the current backend and add one actionable status after Windows and xrdp controls isolate the failing stage. | L for diagnosis and repair, S–M to hide | Medium, hiding could remove working audio for some users | Disposable Windows RDP and xrdp with audio | Fix later |
| C1 | File transfer relies on viewer controls instead of OS copy/paste | Medium | Missing | Static only, Confirmed. `viewer.rs:1492–1545`, `rdp.rs:528–552`, `rdp_clipboard.rs:304–422` wire explicit transfers. `clipboard_sync.rs` handles focused clipboard polling without an OS file-list path. | Ordinary file copy and paste does not reach the transfer backend. | **Delete** the file clipboard promise and retain SSH drag-and-drop upload where supported. If approved, **Native** file-list integration per client platform and interop validation. | S–M to remove, L per platform to implement | High if retained, local file disclosure and writing received files | xrdp and Windows controls | Delete |
| O2 | Inventory has partial package and init coverage | Medium | Bug | Static only, Confirmed coverage gap, Hypothesis for distro-specific reported results. `detect.sh:29–134,197–264` detects pacman but queries only dpkg/RPM for package versions, lacks APK query and focuses on systemd units. `plan.rs:43–48` separately gates mutations. | Installed packages or stopped services can remain unclassified on other families. | **Reuse** the inventory model and add a small native distro-family mapping plus unknown states. Keep automation manual where no VM evidence exists. | L | Medium, bad state may expose the wrong action | Disposable distro matrix | Fix now |
| S3 | xrdp uninstall requires good units and reports command completion before verifying removal | Medium | Bug | Static only, Confirmed implementation, Hypothesis for reported xrdp failure. `plan.rs:188–204,240–244` requires installed units, then stops only xrdp and removes its package. `exec.rs:60–105` stops on error and only checks cancellation between steps. Update/uninstall use 45 s while APT is permitted a 60 s lock wait. `probe.rs:1001–1057` handles completion and schedules detection. | Broken units can prevent removal. Cancellation or lock contention can leave ambiguous partial state. | **Reuse** the action executor and scan. Verify package and listener state before reporting removal. Match command deadlines to APT lock limits and distinguish interrupted and completed steps. | L | High, partially applied destructive changes | Disposable VM | Fix now |
| U3 | Missing services had no reachable install path for VNC or unsupported profiles | Medium | UX / Bug | Static only, Confirmed before `8b31e51`. `show_vnc_footer` created maintenance actions only for installed services; the common footer disabled Install when `build_plan` failed, and the click path silently discarded that error. | Users had no direct install route for missing VNC or OS profiles without reviewed automation, despite manual guidance existing separately. | **Reuse** the existing action plans for supported installs; route unavailable automation through an enabled button to the existing OS-specific manual steps. | S | Low | O1, O2 | Fix now |
| U2 | Protocol settings hardcode dark widget colors | Medium | UX | Static only, Confirmed palette bypass. `ui_kit.rs:12–36,230–241` ignores the supplied palette in key helpers, while service controls take palette colors. | Settings and service surfaces can respond differently to a theme change. Contrast and clipping remain unmeasured. | **Reuse** active palette tokens for the shared controls and keep the borderless resting treatment and focus indicators. | M | Medium, light theme contrast | GUI screenshot matrix | Fix later |
| D1 | Unused SSH streaming helper and stale planner suppressions | Low | Dead code | Executed compiler warnings at `src/remote.rs:228,348`. Static only, Confirmed. Tree-wide Rust references lead only from the unused helper to its private helper. `setup/plan.rs:5,19,30,37` suppresses dead-code warnings with obsolete staging notes. Live caller `probe.rs:1433`. | Maintainers can mistake an unused alternate output path for current execution. | **Delete** the dead helper pair, unused imports and stale allowances where the compiler verifies they are unnecessary. Keep the active executor and its output limits. | S | Low, check all targets for platform references | None | Delete |
| T1 | README service action scope lags the shipped UI | Low | Docs | Static only, Confirmed. README 142–149 calls TigerVNC changes manual-only. `plan.rs:49–119` has install/update/uninstall and `probe.rs:1558–1810` wires session review and execution. | Users and maintainers get conflicting guidance about automation. | **Reuse** the existing support document as the action matrix and update README to match validated behavior. | S | Low | S1, O2 | Fix later |
| T2 | Formatting gate fails and live interop is unrecorded at this revision | Low | Test | Executed formatting failure. Static only, Confirmed. `.github/workflows/remote-desktop-check.yml` invokes Cargo check and has no live targets. `setup/detect.rs:30–35` checks source strings for fallbacks, which cannot validate their behavior. | Compile success cannot detect the planner/parser mismatch or distro failures. | **Reuse** existing fixtures and fake runner to validate all emitted commands without remote mutations. Scope formatting separately from feature work. | M | Low | S1 | Fix now |
| T3 | Python editions overwrite Rust-only config when sharing `servers.json` | High | Bug / data loss | Static only, Confirmed. Python writers at `server_launcher.py:144–148`, `server_launcher_tui.py:240–244`, and `server_launcher_linux.py:245–249` serialize only `{"servers": ...}`. The Windows edition reads a top-level iterable (`server_launcher_windows/server_launcher_windows.py:2361–2386`) and writes only its legacy list (`:2461–2480`). Rust stores `ssh_hosts` and remote desktop settings in the config object (`server_launcher_rust/src/config.rs:288–297`) and RDP/VNC profiles per SSH host (`:103–106`). No rewrite was executed. | Saving from a Python edition can permanently remove SSH host profiles, remote desktop profiles, and Rust settings; the Windows edition may fail to load the Rust object first. | **Reuse** a single shared schema-preserving persistence layer only in a separately approved Python change. Until then, keep the configs separate and do not save a Rust config from Python. | M | High, persistent configuration loss | Python scope approval; backup/round-trip fixture | Defer |

## Deletion candidates

- **D1 (Executed warnings, Static only estimate).** Roughly 130 source lines and no dependency removals were associated with the dead streaming helper pair, which has been removed. The Windows client also had four obsolete planner suppressions and two unreachable intents removed in `df45eee`; a complete repository-wide dead-code audit remains open.
- **C1 (Static only estimate).** Several hundred lines are potentially removable if both RDP file directions are retired. Keep text/image CLIPRDR and SSH upload. Confirm any shared references before tallying.
- **U1 (Executed compile check; static behavior review).** The dead exposure intent and misleading control were removed from both editions. Keep the warning and route its action to manual guidance.
- **Dependency and asset deletion (Not executed).** No proof of an unused dependency or asset was gathered. No deletion is proposed from presence alone.

## Dependency and build delta

**Executed** — Compared the Rust manifest against the merge-base. **Static only** — Roles below describe integration intent. Overall transitive usage and license notices have not been audited.

| Added or enabled | Role |
|---|---|
| `ironrdp` (cliprdr, connector, core, displaycontrol, dvc, graphics, pdu, rdpdr, rdpsnd, session, svc) | Core client and protocol channels without default features. |
| `ironrdp-blocking` | Blocking connector and frame I/O. |
| `ironrdp-bulk` | RDP bulk compression. |
| `ironrdp-egfx` (openh264-libloading) | Graphics pipeline and optional H.264 library loading. |
| `ironrdp-rdpsnd-native` (capture), `ironrdp-rdpeai` | Native playback and microphone capture. |
| `ironrdp-rdpdr-native` | Native redirected drives. |
| `ironrdp-mstsgu` (rustls) | RD Gateway transport. |
| `ironrdp-tls` (rustls-ring) | RDP TLS support. |
| `rustls` (std, ring, tls12), `rustls-native-certs`, `x509-cert` (std) | TLS engine, OS trust roots and certificate key parsing. Surface overlap with IronRDP TLS requires dependency usage evidence. |
| `eframe` persistence | Framework persisted state. |
| `flate2` | VNC compressed update decoding. |
| `arboard` (image-data, wayland-data-control) | Local clipboard text and images. |
| `zeroize`, `des` (zeroize) | Sensitive buffers and legacy VNC authentication. |
| `tokio` (io-util, net, rt, time) | Async gateway stream and deadlines. |
| `x11-dl` | X11 client keyboard support. |
| `windows-sys` (Foundation, JobObjects, Threading, Security, WindowsAndMessaging) | Windows subprocess lifetime and native keyboard/window integration. |

**Not executed** — Release/debug binary size, baseline build time and size deltas. The observed 12.10 s was a cached all-target check and cannot establish them. Optional OpenH264 and FFmpeg, Linux ALSA development dependencies and SSH password helpers have source/docs evidence. Packaged dependency resolution and downstream license notices remain unverified.

## Performance

**Not executed** — Idle CPU, idle RSS, scan CPU/RSS, RDP plus VNC footprint, input latency, rendered frame rate and 30-minute growth have no measurement at this revision. `viewer.rs:1077–1106` contains scheduled statistics refresh. `rdp.rs:59,338` sets a 10 ms input poll and a bounded capture queue. `remote.rs:215–222,265–325,412–420` contains output collection limits. These are code properties, with no implication about actual CPU or memory. To obtain comparable numbers, hold viewport, compositor, desktop resolution, server workload and builds fixed. Sample process and child RSS/CPU every second for idle, scan, one RDP and one VNC, then both for 30 minutes. Record resize and input-to-visible-response latency separately from update-batch rate.

## Security notes

- **Static only.** `trust.rs:206–281` preserves TLS signature verification, checks saved pins and rejects mismatches. Gateway uses a distinct system-trust path. Trust UI outcomes, persistence errors and handshake rollback remain untested.
- **Static only.** `tunnel.rs:41–170,200–307,481–485` has Unix child ownership and Windows local forward/job handling. Unix saved SSH password is passed via descriptor. Reserve/forward timing, cleanup after crash or cancel and host-key interaction remain untested.
- **Static only.** `setup/exec.rs:65–100,110–195` sends sudo password via stdin, redacts matching action-output text and validates command tokens. `setup/history.rs` is a service action record. Comprehensive activity logging coverage, secret lifetime, failure output and truncation were not validated end to end.
- **Static only.** File clipboard has per-file/chunk/count bounds in `rdp_clipboard.rs:9–11,144–275,432–496`. Direct VNC is cleartext, with a viewer warning for public or unknown addresses and tunneled-only VeNCrypt Plain. Drives and capture have distinct opt-ins or actions. Filesystem races, microphone privacy, redaction and recording cleanup remain open runtime checks.
- **Static only, Confirmed.** Python editions do not preserve the Rust config shape. The three POSIX Python writers serialize only `{"servers": ...}` (`server_launcher.py:144–148`, `server_launcher_tui.py:240–244`, `server_launcher_linux.py:245–249`); the Windows edition expects a legacy top-level list and writes only that list (`server_launcher_windows/server_launcher_windows.py:2361–2386,2461–2480`). Rust config includes top-level `ssh_hosts`/`remote_desktop` and per-host `rdp`/`vnc` profiles (`server_launcher_rust/src/config.rs:103–106,288–297`). No Python code was executed and no file was rewritten. Do not use a Python edition to save the Rust `servers.json`; changing Python is outside the approved scope.

## User decisions and checklist

The following directions supersede the defaults from the original audit stop.

1. **RDP file clipboard:** keep the top-center download/upload prompts and
   implement the file transfer path. The prompts are implemented; OS clipboard
   and protocol interop validation remains.
2. **RDP audio:** retain Local playback and continue diagnosis. Install the
   matching xrdp session module where a reviewed package is available. For
   classic VNC/RFB, show the detected host sound stack and state that this
   client has no audio channel; do not install an unused sound daemon.
3. **Windows hosts:** identify Windows during the initial SSH scan and provide
   Windows-specific manual steps and reviewed service automation. Do not enable
   RDP or install a VNC product unless its action is separately validated.
4. **Linux:** identify every OS from `/etc/os-release`. Use exact, verified
   profiles for automation and `ID_LIKE` for conservative manual hints.
   Unsupported IDs still get detected and receive manual-only instructions;
   they must not be presented as automatically supported.
5. **Dead code:** delete dead helpers and controls. D1 and U1 code have been
   removed; recheck the remaining inventory before closeout.
6. **Uninstall:** targeted package removal only, with process/session safety,
   explicit errors and verification. Purge and autoremove stay opt-in.

| ID | Title | Sev | Type | User direction | Current implementation status |
|---|---|---|---|---|---|
| S1 | TigerVNC uninstall rejection | High | Bug | Fix | Fixed-command APT removal plan committed; disposable VM verification pending. |
| S2 | Implicit purge/autoremove | High | Security | Delete implicit cleanup | Removed from both client editions; Windows client also blocks active/unknown VNC state. Remote all-targets checks passed; VM verification pending. |
| U1 | Dead exposure action | High | Dead code | Remove and show manual guidance | Removed in code. |
| O1 | Windows detection missing | High | Missing | Detect OS first; Windows instructions and reviewed actions | Implemented in code; Windows VM matrix pending. |
| C2 | RDP audio | High | Bug | Keep option and diagnose; VNC must describe actual capability | Both client Service Managers expose RDP module status/action when detected. VNC reports its host sound stack and no RFB audio channel, without an audio install action. Audible runtime checks pending; module installation is APT-only. |
| C1 | RDP file clipboard | Medium | Missing | Implement prompts and transfers | Prompts and OS file-list path present; interop tests pending. |
| O2 | Partial Linux detection | Medium | Bug | Detect all IDs; automate reviewed profiles, manual fallback elsewhere | Primary client has OS-first dispatch and broader automation profiles. Windows client now provides distro-family manual package hints and Alpine OpenRC/APK inventory; additional automation profiles and VM validation remain. |
| S3 | xrdp uninstall recovery, ordering and timeout | Medium | Bug | Fix and verify | Planner fixes committed in `9a8aacc` and `9043cfb`; all-targets checks passed; destructive VM matrix pending. |
| U3 | Install button and manual fallback for not-installed states | Medium | UX / Bug | Fix | Primary client: `8b31e51`, gated by `284dc50`. Windows client: `e1e15eb`, fixture path corrected in `ae3bca9`. Confirmed absence offers install or manual steps; unknown state does not. VNC session actions wait for installation. Remote all-targets checks passed for both crates; UI runtime check pending. |
| U2 | Hardcoded widget palette | Medium | UX | Fix | Theme colors changed; visual matrix pending. |
| D1 | Unused helper and suppressions | Low | Dead code | Delete | Removed in code; full dead-code inventory remains. |
| T1 | Stale support documentation | Low | Docs | Fix | Updated; reconcile after runtime validation. |
| T2 | Validation and formatting gaps | Low | Test | Fix | Fixtures and CI added; Cargo tests/Clippy/formatting baseline remain unexecuted. |
| T3 | Python config overwrite/data loss | High | Bug / data loss | Defer; do not share writable config | Static compatibility defect confirmed. Python remains out of scope; a schema-preserving change requires separate approval. |

## Branch commit inventory

**Executed** — `git log --reverse --format='%h %s' abc7e73..9bb1ba7`. Subjects below are the commit-level feature descriptions. The range includes unrelated work beyond remote desktop. Subjects are historical descriptions, not validation results.

```text
f3ef278 docs(remote): document remote desktop design
628b0cc feat(config): add optional remote desktop profiles
d39327c feat(creds): bind remote desktop credentials to protocol targets
2987da2 refactor(ui): split the remote PC editor into tabs
1900dc0 feat(ui): configure RDP and VNC host profiles
4f9cbac fix(ui): show launcher errors in corner notifications
b980092 feat(creds): save desktop passwords from the host editor
5cc80b2 fix(ssh): notify connection errors outside the header
230c07c feat(probe): test direct RDP and VNC handshakes
5499877 feat(ui): add remote desktop menu and palette actions
2495bc8 feat(remote-desktop): launch isolated native viewer windows
7f9898a feat(viewer): render bounded framebuffer updates
14c0867 feat(vnc): render live raw framebuffer updates
6600987 feat(vnc): handle CopyRect and desktop size updates
c871ac3 feat(vnc): authenticate with saved classic VNC passwords
4b14546 feat(tunnel): forward VNC over the saved SSH host
e760553 feat(vnc): forward viewer keyboard and pointer input
8025be9 feat(rdp): connect the native viewer with IronRDP
61ebf5a feat(rdp): forward keyboard and pointer input
e04d55c feat(rdp): verify and remember server fingerprints
36dde1d feat(capture): save remote desktop screenshots as PNG
cce07a3 feat(rdp): handle dynamic desktop resizing
7d24f98 feat(input): add remote desktop Send keys menu
908f6c0 fix(creds): retain remote desktop password drafts until saved
be04d4e fix(vnc): accept longer passwords in classic authentication
d72c5e7 fix(vnc): explain direct connection failures
44fba48 fix(rdp): align security choices with viewer support
d9735a6 fix(rdp): migrate saved legacy security to Auto
b9f926a fix(vnc): keep mouse input available during initial rendering
5919bda feat(vnc): add remote resolution presets
dcdd633 perf(vnc): reduce frame bandwidth and tolerate slow tunnel startup
a28749a feat(vnc): show live viewer frame rate
bd9d615 feat(vnc): share text through the session clipboard
fce174c perf(rdp): reduce input latency and show live FPS
aeeca16 feat(remote-desktop): reconnect interrupted sessions
dc71c3a feat(viewer): allow manual retry after session failure
63102b2 fix(remote-desktop): stagger automatic reconnect attempts
7de791b fix(viewer): make retry cancellation immediate
6b68fb7 feat(viewer): show remote session statistics
6e514da feat(viewer): show average protocol receive rate
284f894 feat(viewer): add a pinnable remote desktop toolbar
c7e104c feat(rdp): toggle remote resizing in the viewer
06a13ce feat(rdp): match the local monitor resolution at connect
da986c4 feat(clipboard): receive Unicode text from RDP sessions
f2ab086 feat(clipboard): send Unicode text to RDP sessions
c71a129 feat(clipboard): show transfer activity in remote viewer
93092ad fix(clipboard): isolate RDP clipboard encoding failures
04ebffc fix(vnc): skip oversized clipboard text without ending sessions
fec4201 feat(capture): optionally copy remote screenshots to clipboard
57de458 feat(viewer): upload dropped files through SSH
7b14356 fix(viewer): keep upload feedback independent of remote sizing
14f29aa fix(capture): queue screenshots during VNC frame updates
18c1eee feat(ui): add protocol settings to the remote desktop menu
7f2a8ba feat(viewer): open protocol settings from failed sessions
c44dce4 feat(ui): show open remote desktop session counts
ea6a914 feat(capture): record remote desktop sessions to MP4
535ee9e feat(capture): fall back to PNG sequence without FFmpeg
71a488e fix(capture): keep recording through remote resize
4181caf feat(capture): show recorded duration in the viewer
ab77623 feat(capture): show recording output size
e30e7c6 perf(capture): reuse unchanged remote frames
a76943d fix(remote-desktop): keep recording recoverable during capture
6e6aec4 feat(remote-desktop): clarify protocol setup actions
e187e5e perf(rdp): enable bulk compression
7ac9453 fix(clipboard): support local-to-remote-only RDP
1855bf5 fix(vnc): allow direct connections with an encryption warning
96afeea feat(settings): add remote desktop viewer preferences
90e0693 fix(credentials): keep desktop passwords across tunnel mode changes
5456045 style(remote-desktop): clarify protocol menu settings
05d9204 fix(clipboard): sync focused local text to remote sessions
a9afa28 fix(rdp): restore bulk decoder after reactivation
b53d4de docs(remote-desktop): document current RDP and VNC support
e5b90ff style(remote-desktop): clarify protocol menu settings
4f7922d feat(settings): manage trusted RDP certificates
e005b97 docs(remote-desktop): update trust settings notes
8a2e4e3 feat(settings): choose remote desktop screenshot folder
4e44cf5 feat(settings): choose remote desktop recording folder
1989f7f feat(settings): configure remote recording frame rate
a33a5d0 feat(settings): select remote recording format
f782774 feat(settings): remember screenshot clipboard preference
96c54cb test(vnc): verify direct connection route
8d1bf5b perf(remote-desktop): upload bounded framebuffer damage
e1ad949 style(remote-desktop): clarify protocol settings actions
e49e5fd feat(rdp): add selectable display painting
81dc611 perf(rdp): batch framebuffer damage publication
7429f49 feat(remote-desktop): support Windows SSH tunnels
02f9784 feat(vnc): forward extra pointer buttons
89d6813 feat(vnc): decode ZRLE framebuffer updates
ef1ab23 feat(rdp): forward extended mouse buttons
0d4bf23 fix(clipboard): retry native clipboard setup
4708b3c feat(clipboard): add bounded RDP image sync
d4e2832 fix(viewer): measure remote display update rate
8868c14 fix(input): preserve physical keys for RDP
49b2249 feat(rdp): add selectable frame painting
a6234dd feat(rdp): negotiate two-monitor layouts
22248fb docs(remote-desktop): describe RDP dual-display support
b77d366 feat(rdp): add quality presets
4fa13ff docs(remote-desktop): describe RDP painting options
85f5256 fix(rdp): clarify best quality label
f1a7019 feat(remote-desktop): show drag upload progress
0e3e0e5 perf(remote-desktop): drop duplicate pointer updates
3dd2b65 perf(remote-desktop): avoid disconnecting on mouse motion overflow
1123802 feat(remote-desktop): show live receive bandwidth
d2035e6 fix(rdp): mark unsupported redirection options
e069f0e fix(remote-desktop): label unsupported profile options
22c2f96 fix(vnc): honor configured color depth in auto mode
692c090 feat(rdp): clarify full-frame repaint option
c5a2839 fix(vnc): explain unsupported clipboard content
37d7a43 docs(rdp): record graphics pipeline performance gap
35c6e55 feat(rdp): add Remmina display and input options
bcecdcf fix(rdp): render the remote pointer
7c2677a docs(remote-desktop): update RDP display options
b707b2d feat(vnc): configure direct TCP user timeout
2f13b1b feat(vnc): render remote cursor shapes
2c8249e feat(vnc): add remote cursor display toggle
ce3c2fe fix(vnc): support X cursor shapes
ee47794 fix(vnc): reject truncated passwords
6004981 docs(remote-desktop): add verification guide
3351f58 fix(rdp): clarify automatic security mode
9f97915 docs(remote-desktop): update EGFX migration notes
1ddf9b1 feat(rdp): enable live EGFX framebuffer updates
e891b78 docs(remote-desktop): document EGFX live rendering checks
7174ce6 feat(rdp): add GFX RFX profile selection
c6baa10 feat(probe): detect remote desktop services over SSH
d434b9f docs(remote-desktop): document server detection and RFX profiles
26553a5 docs(probe): include remote desktop setup commands
dac47d7 fix(probe): make setup hints selectable
4ac71f6 feat(input): forward Unicode text to remote sessions
7789628 feat(rdp): add 256-color bitmap profile
964de1a feat(vnc): add close-on-failure option
d1aed66 docs(readme): update remote desktop profile notes
dc9ebcc fix(remote-desktop): retry initial connection failures
ccf5bbf docs(remote-desktop): cover initial reconnect retries
a3433ea chore(git): ignore local RDP trust pins
4311dbc feat(rdp): add optional AVC decoder profiles
7455ad0 feat(vnc): organize protocol settings
fe49dac fix(clipboard): retry temporary local clipboard failures
fb26637 docs(remote-desktop): update VNC and clipboard behavior
36b5dc1 fix(rdp): let auto negotiate encrypted TLS fallback
a8e3156 test(clipboard): correct bottom-up DIB row expectation
7f17c73 feat(vnc): decode Tight framebuffer encoding
5a1d037 docs(vnc): document Tight framebuffer support
43f92ca fix(vnc): recognize CGNAT as private network
3fb45b6 docs(remote-desktop): include Tight encoding in VNC checks
67617cb test(rdp): guard encrypted security negotiation modes
c3d005c fix(vnc): choose tunnel default based on host address
833b4af feat(rdp): play remote audio locally
634ae68 chore(deps): lock RDP audio dependencies
7ba0b10 fix(rdp): expose local audio playback setting
53b8f67 feat(rdp): add opt-in microphone capture
9fbfc4e fix(rdp): queue microphone DVC service messages
9a209ef fix(rdp): enable SVC message routing
688d72d chore(deps): lock RDP microphone capture
c1b9efa docs(rdp): document opt-in microphone capture
aa66d21 feat(rdp): add dynamic audio playback channels
ab1153f feat(rdp): share local folders with remote desktops
a3c92dd fix(rdp): use public drive backend protocol types
6738441 chore(deps): lock native RDP drive backend
6df4705 feat(input): forward committed RDP text composition
e5961f6 fix(rdp): confirm local folder sharing permissions
dd34562 docs(rdp): document folder and IME support
7571036 fix(rdp): remove stale AVC availability warning
3aea9a2 feat(rdp): add RD Gateway transport
11eeab5 fix(rdp): keep gateway stream sync-safe
c9ab737 fix(rdp): split gateway input and output streams
6a61c1e feat(probe): test configured desktop routes
646f401 fix(probe): support trait object transports
4b4af93 fix(rdp): honor opt-in microphone capture
763a3d0 feat(rdp): enable administrative sessions
3c3207e fix(probe): scope cached status by host
c81b8b3 fix(remote-desktop): prompt for session passwords
fea6d4e fix(viewer): align disconnected state tuple
c9cad82 ci(packaging): recommend ffmpeg for recordings
8ec3a0d fix(vnc): distinguish missing password from unsupported auth
94f061c docs(remote-desktop): record endpoint handshake check
a835aee ci(remote-desktop): check Windows target
2323ee7 fix(windows): add Tauri resource icon
d0409ef fix(windows): compile service file handlers
c3e9d45 docs(remote-desktop): record cross-platform checks
8862062 fix(clipboard): detect image-only local clipboard
ea9cc7a docs(remote-desktop): record clipboard compile checks
959adb0 docs(remote-desktop): clarify keyboard shortcut limits
71b410f ci(remote-desktop): check Linux and Windows
f4abb2b fix(clipboard): keep latest pending clipboard payload
cb6429a test(clipboard): cover latest payload ordering
20c0854 feat(viewer): remember per-session window geometry
e716218 ci(release): ship remote desktop enabled Windows app
fb93c10 fix(release): include Windows icon in Rust app bundle
c2feb19 fix(clipboard): report local clipboard write failures
1b63406 fix(clipboard): import notice helpers in test
6498b5c fix(clipboard): fall back across offered RDP formats
389563d docs(remote-desktop): cover clipboard format fallback
d885985 fix(clipboard): offer legacy RDP image format
cec4509 fix(credentials): bind RDP passwords to gateway
3b2882b fix(tunnel): preserve Windows SSH local forwarding
a21993d fix(rdp): create gateway timeout within runtime
5275811 fix(vnc): encode Unicode keyboard input
88ba399 feat(viewer): add RDP view-only mode
c746299 fix(viewer): show password retry after reconnect
b0e5e8a docs(remote-desktop): record recent regression checks
3c6e78a fix(tunnel): isolate Windows SSH forwarding config
262d6f1 fix(remote-desktop): retain session passwords for reconnects
4ab7491 fix(vnc): apply Tight quality presets
6c80002 feat(settings): configure recording FFmpeg path
7281089 fix(recording): label PNG output accurately
e85e826 feat(settings): add remote desktop profile defaults
d37fec9 feat(recording): support WebM output
5cd4037 feat(settings): add viewer scaling and reconnect defaults
729a7e4 feat(clipboard): configure RDP image transfer limit
da13f96 fix(clipboard): bound configured image limits
31b17ab feat(tunnel): support saved SSH passwords on Windows
2e3665b fix(tunnel): pass saved credential to Windows askpass
3a88718 feat(input): add viewer keyboard capture toggle
1e2d8d0 feat(input): route captured keyboard shortcuts to remote
5e4eb2c fix(input): verify focused viewer before X11 grab
5dbeec9 fix(clipboard): enable Wayland data control
d7672cf docs(remote-desktop): clarify clipboard and focus handling
9dee020 fix(remote-desktop): capture focused keyboard by default
5a71bb6 test(input): cover default keyboard forwarding
433a295 feat(input): add configurable right ctrl host shortcuts
84d7582 fix(input): route remote viewers through XWayland on Wayland
c193022 fix(input): probe XWayland before selecting viewer backend
a59c899 fix(remote-desktop): focus viewer for keyboard capture
2b0d566 feat(clipboard): share local files over RDP
9d880b9 test(clipboard): cover locked RDP file snapshots
1d5b64b feat(clipboard): download remote RDP clipboard files
25be261 fix(input): forward system keys to focused remote viewer
dc168b2 perf(rdp): start at measured viewport resolution
8bcf0aa docs(remote-desktop): verify initial RDP viewport
482681b perf(rdp): prepare damaged pixels outside shared lock
b85e25c docs(remote-desktop): cover RDP frame responsiveness
d785ace feat(input): expose direct remote keyboard capture
309023d feat(vnc): support tunneled VeNCrypt username auth
37bea81 fix(rdp): disable AVC without a decoder
5d6b301 fix(input): forward system keys to remote sessions
ea3172a fix(clipboard): revoke stale shared files
8fd5d00 docs(remote-desktop): document Windows host key capture
b39721b fix(input): retry Linux keyboard grab on focus race
43d06a1 fix(windows): import remote desktop protocol correctly
d458031 fix(input): capture remote keys before first frame
c2620f8 docs(remote-desktop): refresh verification status
b60f68b docs(remote-desktop): document Windows password tunnels
de94994 perf(rdp): merge overlapping framebuffer damage
409c18b docs(vnc): clarify tunneled username authentication
ff3a54e refactor(rdp): reuse framebuffer region helpers
3ef214b fix(input): request XWayland shortcut capture
a592022 perf(rdp): preserve sparse updates at damage cap
846cd62 docs(remote-desktop): document Mutter keyboard grabs
91f6a83 fix(ui): clarify remote keyboard capture limits
7d2ba21 fix(rdp): clarify local texture upload modes
d8b64bb fix(rdp): hide duplicate local cursor over canvas
089b1e9 fix(rdp): show only the local mouse pointer
f5898fa fix(clipboard): validate image size before copying bytes
4387bb7 docs(remote-desktop): add implementation audit roadmap
38e6555 fix(recording): bound FFmpeg shutdown and frame backlog
dba3877 test(rdp): lock in host cursor rendering mode
e4775a8 perf(rdp): bound damage region merging work
b61eb90 fix(clipboard): include dimensions in image fingerprints
b166384 perf(recording): reuse frame buffer when writer catches up
4754177 test(recording): cover stuck encoder shutdown
6c2fa96 docs(remote-desktop): track roadmap execution status
e14e31a docs(remote-desktop): record test PC compile result
80eb6da docs(remote-desktop): record test target limitation
70f7af7 docs(remote-desktop): diagnose unavailable test RDP service
f07e0a0 docs(remote-desktop): record Linux and Windows CI results
f3753ce feat(ui): compact remote desktop controls and profiles
79eff99 fix(recording): count only queued frames
c686a2f fix(viewer): report update and upload rates
c63fd64 docs(remote-desktop): update roadmap evidence
729f57f docs(remote-desktop): clarify recorder follow-up
b71857d fix(clipboard): validate image bounds before copy
aafd7f6 fix(clipboard): remove partial downloads on drop
b78315e docs(remote-desktop): record clipboard transfer fixes
8826aab docs(remote-desktop): clarify roadmap evidence
febaf61 fix(recording): preserve cadence when frames drop
ad1d5fe docs(remote-desktop): document CFR frame recovery
a5e2e20 docs(remote-desktop): record live protocol probes
3ccea1a feat(ui): polish remote desktop toolbar
7af2e50 test(rdp): cover framebuffer damage reconstruction
cef6f78 docs(remote-desktop): update framebuffer roadmap evidence
88d3e7b fix(rdp): refresh channels after reactivation
40f004f docs(remote-desktop): record resize reactivation fix
b3d368f docs(remote-desktop): record Windows cross-check blocker
e97fc22 feat(ui): polish RDP and VNC settings panels
d7378bd docs(remote-desktop): update roadmap verification revision
0d8e069 docs(remote-desktop): record credential save audit
d4d112a docs(remote-desktop): refresh test host probe evidence
9b86ce3 docs(remote-desktop): record credential transport review
55a8593 fix(remote-desktop): load toolbar icon font in viewer
f2569cd docs(remote-desktop): record current xrdp TLS health
0c78466 feat(remote-desktop): improve viewer toolbar telemetry
defcedb fix(rdp): clear stale frame after display reactivation
c65ddce feat(vnc): download remote clipboard files over SSH
5afda09 fix(vnc): own shared state in clipboard worker
0ead04b docs(setup): add remote service manager roadmap
3e4cdcf feat(setup): add read-only remote service inventory
689453f docs(setup): record verified service support boundaries
c8427de fix(viewer): reserve space for pinned toolbar
65a1de2 feat(setup): offer detected service port
33118d7 feat(setup): add manual service recovery guidance
0cbc01a feat(ui): group remote service checks in a card
2d9a415 fix(setup): add proc listener fallback
9367ad5 feat(setup): add verified xrdp action plans
b19ac9c feat(setup): run approved xrdp service plans
ff130f6 feat(setup): report xrdp action progress
aeeae80 feat(setup): add manual rescan action
596aa9e feat(setup): validate sudo before xrdp actions
68ae2ed feat(setup): show failed service log tails
6c68319 fix(setup): require running service for ready status
43292ab fix(remote-desktop): invalidate scans for profile changes
e6c2b2d fix(viewer): keep pinned toolbar above remote frame
1260f5d fix(setup): scope sudo authentication to approved actions
165d69b fix(setup): keep action approval visible while running
4955b1e fix(setup): report cancellation at the final step
92df98c feat(setup): apply detected ports after service actions
5f637ae feat(setup): explain common service action failures
8c6927f fix(viewer): give pinned toolbar enough vertical space
dd79c28 test(config): cover legacy file save and reload
6e12801 fix(setup): use detected VNC display ports
8f2adfd refactor(setup): derive readiness outside the UI
bfe2a35 docs(remote): add service-manager agent handoff
3f8471e fix(probe): honor detected listener address through SSH tunnel
66d632d docs(remote): refresh service-manager handoff
8586999 fix(probe): route manual checks by detected bind
8d89f2b docs(remote): update service-manager handoff
65040af fix(remote-desktop): tunnel to detected listener address
8959ec7 docs(remote): update service-manager handoff
e435b4a test(setup): cover listener bind variants
64f11b2 feat(ui): clarify remote service status cards
af1b4fb docs(remote): refresh service manager handoff
d906063 fix(setup): verify the selected RDP port
a525af7 fix(ui): use warning color for pending service states
5b40df1 feat(ui): collapse remote host details by default
8d29e80 test(setup): cover supported xrdp action plans
718eee1 docs(remote): refresh service manager handoff
055c751 feat(ui): show service scan placeholder
63d8d97 feat(ui): copy manual command groups
9b72659 test(setup): cover specific and localhost exposure
8a1eba7 docs(readme): explain remote desktop service controls
c47f26f docs(remote): record service manager verification
e640963 docs(remote): update roadmap progress handoff
5869e1f feat(ui): compact service status checks
3e3771e docs(remote): update service manager handoff
203cf1e test(setup): guard listener detection fallbacks
dc99b18 docs(remote): record detector check limits
408a386 feat(setup): record service action history
ecf010d docs(remote): track service history progress
7249c3c feat(setup): capture prior service state
2c33446 feat(setup): add approved xrdp undo
2ee98be docs(remote): update undo progress handoff
e4c9b0b fix(setup): preserve manually selected ports
5ffa060 docs(remote): update service manager handoff
3ff3d9a fix(setup): explain common service action failures
f7310bf fix(setup): require detected apt before install plan
e3bc5b9 docs(remote): refresh service manager handoff
e80e5ce fix(setup): explain SSH scan failures
532bbdf feat(setup): show action effects before approval
d297d04 docs(remote): refresh service manager evidence
af3c791 fix(setup): summarize connection check failures
e9eaeef fix(setup): separate xrdp start and boot enable
dfb2e48 feat(setup): record verified distro in action history
f45365f docs(remote): update setup history handoff
b8e89dc fix(setup): match VNC guide display to port
0dfaae5 docs(remote): update VNC guidance handoff
da37199 docs(remote): update connection diagnosis handoff
a0757ea fix(setup): report completed steps on failure
a45f10b docs(remote): update partial-action handoff
252f38f fix(setup): redact operation secrets from output
7c2cf61 docs(remote): record secret output redaction
4603942 fix(setup): make apt install steps resilient
88e8f16 test(setup): add fake-runner tests and update service manager docs
d313431 feat(remote): add bounded streaming SSH stdin helper
bfccf06 feat(setup): scan xrdp/TigerVNC only on user request in a separate window
dcb75f7 feat(setup): add reviewed uninstall action for xrdp and TigerVNC
fdcd6d2 style(setup): polish action review modal with step cards and command wells
3da07e4 feat(setup): add package-only TigerVNC install action
c15bdc1 feat(setup): add Scan again button next to Uninstall
1e78d36 fix(setup): clear stale cache after uninstall; add Update action and compact title bar
6c3bc15 style(setup): polish action review dialog with compact title bar and refined fonts
04684c1 style(setup): match popup window font sizes to app default (12pt)
e29d64c feat(setup): add TigerVNC start configuration inputs and Start VNC button
368b8f8 fix(setup): resolve borrow and ssh_probe_output args in VNC start config
3708f75 fix(setup): use build_ssh_command and scope show_vnc_start_config call
33d6524 fix(setup): show build_plan reason when service action buttons are blocked
4175bd7 feat(setup): pipe VNC password via SSH stdin and prompt for missing VNC/RDP password on connect
5075184 fix(setup): fix credentials::load Result unwrap and ssh_probe_output_with_stdin args
23b6b65 feat(setup): add Reinstall button when service is in Failed state
d873c20 fix(setup): purge both tigervnc-standalone-server and tigervnc-common on VNC uninstall
549287e style(setup): add popup window border, shadow, and ASCII close button
3cb5008 fix(setup): use egui::epaint::Shadow struct for popup window shadow
9a93108 feat(setup): add Stop VNC and Restart VNC buttons when TigerVNC is running
8e5c734 style(setup): make Recent service changes scrollable and collapsed by default
71d10b3 style(setup): improve popup UI — protocol pill, round close btn, colored row icons, styled action buttons
3d82ab1 style(setup): compact listener display to single line with port and exposure suffix
525fb73 style(modals): reduce Edit Remote PC height — compact banner, tighter spacing, host+port on one row
704519a style(setup): wrap service manager content in ScrollArea, style close button as round pill
fd2b0fd style(viewer): unify all toolbar icon button sizes to 30x28
f77c1a5 fix(viewer): return menu_button response from ui.scope
2bf6716 style(setup): use borderless elevated cards for Service Manager and VNC session config
a2afe72 style(setup): redesign Service Manager status card with 4-column KPI strip and display pill
a880a14 fix(setup): use &str for svc_val in KPI strip
65db4fe style(setup): use ASCII X close icon and borderless exposure warning banner
6bb5a01 fix(ui): remove resting strokes from Service Manager dialog controls; add borderless style helpers
be1a6c8 test(ui): add view-model matrix, password validation, and borderless style-audit tests for Service Manager
99a3e3c docs(ui): describe borderless Service Manager UI in SERVICE_MANAGER.md
74490ce feat(ui): top tabs for Service Manager dialog; blur background on Edit Remote PC modal
86a8b63 fix(ui): refine Service Manager dialog layout and controls
abf4d1f fix(ui): stabilize Service Manager layout and actions
4a9aa82 fix(ui): add VNC session dialogs and polish action review
502cdbc fix(ui): lock modal and menu dimensions
bd2ddf1 fix(ui): tighten modal and menu sizes
4c064fa fix(remote-desktop): stabilize settings dialog layout
43c56a1 fix(remote-desktop): stabilize settings dialog layout
a05acfc fix(remote-desktop): constrain two-column field rows
6ec1ea2 fix(remote-desktop): simplify settings sections
f799f5c fix(remote-desktop): align service enable controls
b9a83fb fix(remote-desktop): align switch labels
68620ba chore(remote-desktop): remove microphone hint
fda4633 fix(remote-desktop): size exposure warning to content
1318632 fix(remote-desktop): make exposure warning clickable
1512709 fix(remote-desktop): clip settings scroll viewport
29ee3d3 fix(remote-desktop): align service status columns
6730398 fix(remote-desktop): preserve scroll clip in numeric fields
9bb1ba7 feat(windows): add remote desktop support
```
