# Remote Desktop audit remediation

## Luna handoff — resume here

**Goal:** complete every remediation approved in [AUDIT.md](AUDIT.md). The
implementation checklist below tracks the remaining work. Sections 1–6
retain the detailed requirements and test cases.

Start with `git status --short --branch` and `git log -15 --oneline`. Work on
`vnc/rdp`. Recheck the listed source before editing because branch state can
advance. Take one item per commit. Use the smallest change that covers the real
entry point and add a regression fixture when behavior changes.

Latest product revision is `df45eee`. This commit fixes the remaining Windows-client exposure-warning control by routing it to Manual Steps and deleting its unsupported action intent. Remote all-targets checks and workflow `46271061653` passed for both crates. Commits `9a8aacc` and `9043cfb` address
S3 by using package-manager removal commands with APT lock handling, allowing
safe removal when xrdp units are missing, showing detected listener PID/owner
details, and ordering systemd/OpenRC stop and disable before package removal.
Commit `c20e505` applies targeted TigerVNC removal and active/unknown-state
refusal to the separate Windows client. Commits `e1e15eb` and `ae3bca9` add
confirmed-missing install routing to its RDP/VNC UI and compile-check fixture.
Commit `a96dbe3` adds OS-aware package hints for recognized Linux families,
`ID_LIKE` derivatives and Windows in that client's Manual Steps view, and
detects APK on Alpine. Automated service actions and init detection still need
parity and target validation.
Commit `3de2ba2` adds PulseAudio/PipeWire host detection and matching APT xrdp
audio-module actions in the Windows client. Both client UIs report that classic
VNC/RFB has no audio channel and show the detected host sound server without
offering a useless VNC audio install.
Commit `88063e1` adds Alpine/OpenRC init detection and xrdp state inventory to
the Windows client. Its current `detect.sh` passed an absent-service and a
registered-stopped dummy service scan in disposable Alpine 3.23.
Commit `385aec4` aligns the Windows client's xrdp uninstall with stop, disable,
targeted removal and process/service-state checks, and displays listener PID
and owner in the approval warning.
Commits `8b31e51` and `284dc50` ensure confirmed missing services expose either
a reviewed automatic install or an enabled route to OS-specific manual install
steps; unscanned/unknown states do not show install controls, and VNC session
controls wait until installation is detected.
The primary client's `detect.sh` and Windows client's inventory script each
reported OpenRC absent/stopped service states in disposable Alpine 3.23. The
Windows-client output included `os_id=alpine`, `package_manager=apk`, and init
`openrc`; a registered dummy service was present, inactive and enabled. The
dummy service was not started; package/action behavior remains unverified. The
designated SSH PC passed `cargo check --locked --all-targets` for both Rust
client crates after fetching `385aec4` without warnings. Workflow `46269954365`
also passed Linux plus Windows-target checks for both crates at that revision.
These checks compile but do not execute test assertions. Additional distro
profiles and Windows-client automated service actions remain unverified.
The Windows CI workflow history includes `46251030472` passing Linux and both Windows crate
targets at `ffcd7f2`; workflow `46252669234` passed all three at `a0f16d9`.
Workflow `46252870698` for `8fe0037` passed Linux and both Windows crate checks. The
shell inventory script ran as root in Ubuntu 24.04, Debian 13, Fedora 44,
Rocky 9.9, openSUSE Leap 16, Arch and Alpine 3.23 containers. Each reported the
expected OS ID and package manager. Minimal images exercised the missing-`ss`
path without failing. Debian 13, Ubuntu 24.04, Alpine 3.23 and openSUSE Leap 16
also completed as UID 65534 with `sudo_available=0`. An OS-release fixture
selected APT for a Linux
Mint-like identity and returned `unknown` for a Gentoo-like identity even when
apt-get was present. These runs did not exercise SSH or the Rust parser.
In a separate disposable openSUSE scan fixture, Zypper installed xrdp
`0.9.26-bp160.2.1` and xorg-x11-Xvnc `1.15.0-160000.4.1`; the inventory
reported both packages installed. No services were started because the
container did not run an init system.
Earlier fixtures also covered Alpine package/listener discovery, a non-root
OpenSSH command and a Debian dependency-safe removal check. Live service actions
and GUI/session checks remain separate.

Elevated `virsh list --all` returned no guests. No disposable Linux or Windows
VM is currently configured for service-action or host-session verification.

At `8fe0037`, manual package hints can be selected from a recognized
`ID_LIKE` family. Unsupported Linux IDs show their detected identity and safe
manual-only guidance without guessed commands or empty command panels.
Automation still requires an exact supported `os_id` and package-manager
match. Regression fixtures are compiled by the remote all-targets check but
have not been executed because the workspace permits `cargo check` only.

| Order | Remaining work | Start here | Evidence required to close |
|---|---|---|---|
| 1 | Linux service actions and removal | `setup/{plan,exec,detect}.rs`, `setup/scripts/detect.sh`, `probe.rs`. Distro package plans and xrdp init controls exist. TigerVNC still needs verified per-user lifecycle behavior beyond existing paths. Inspect password setup, current process ownership, stop/disable ordering, and post-remove inventory. | Use disposable systemd/OpenRC VMs for supported actions. Capture actual command output, fresh service state, unrelated packages, denied privileges, failure and cancellation. Use containers only for scan/command fixtures. |
| 2 | Windows service actions | `setup/scripts/detect.ps1`, `setup/{plan,exec,manual}.rs`, `probe.rs`. Existing reviewed controls cover installed services. RDP enablement and vendor package actions still need validated support where available. | Test real OpenSSH with cmd.exe and PowerShell on a disposable Windows VM. Cover edition, startup state, policy, elevation, exact vendor services, and no unexpected firewall changes. |
| 3 | Clipboard transfers | `viewer.rs`, `clipboard_sync.rs`, `rdp_clipboard.rs`, `rdp.rs`, `vnc.rs`. Both editions have top-center prompts. `ecfdeff` binds download approval to the displayed remote clipboard revision. | Test contents, cancellation, stale same-count offers, reconnect, clipboard directions, and view-only against Windows RDP and xrdp. Verify X11, native Wayland, and Windows clipboard file-list support. |
| 4 | Audio | `rdp.rs::SharedPlayback`, `setup/scripts/detect.sh`, `setup/plan.rs`, `probe.rs`. Audio installation uses detected APT candidates. The viewer reports negotiation and receipt. | Verify Windows RDP as a control and actual audible xrdp output with PulseAudio/PipeWire. Distinguish backend output failure from a missing server stream. Keep classic VNC audio claims limited to capabilities actually implemented. |
| 5 | UI and performance | `ui_kit.rs`, `modals.rs`, `probe.rs`, `viewer.rs`. Shared controls use active theme colors. | Capture the theme/DPI/modal states from the audit, check keyboard and scroll behavior, and record comparable idle CPU/RSS and a 30-minute dual-session sample. Use a build or binary for the exact revision under test only if authorized by the workspace rules. |
| 6 | Closeout | [Service Manager notes](../remote-desktop/SERVICE_MANAGER.md), [Testing](../remote-desktop/TESTING.md), and the audit findings. | Mark each finding with exact executed/static/unexecuted evidence. Reconcile support claims and record unresolved actions before changing goal status. |

For product edits, run `git diff --check`, commit, and push only this branch.
On the designated SSH PC use `~/coding/Server_Launcher`, check for tracked
changes, fetch and fast-forward, then run
`cargo check --locked --all-targets --manifest-path server_launcher_rust/Cargo.toml`.
Keep the SSH address out of committed files. Use the Windows workflow for a
native target compile check. The Cargo-check-only invariant remains in force.
Never run service mutation tests on a real host. Use a disposable guest and
disclose which assertions actually ran.

## Scope and shipping gates

**Out of scope / safety note (T3):** Do not edit the Python editions in this roadmap. Static inspection confirms their writers do not preserve Rust's `ssh_hosts`, per-host RDP/VNC profiles, or `remote_desktop` settings; the Windows edition also expects a legacy top-level list. Until a separate Python change is approved and verified with a round-trip fixture, users must not save the Rust `servers.json` from a Python edition. This is a known data-loss risk, not an approved implementation item.

User direction is to keep the file-transfer prompts, retain and diagnose RDP
audio, identify Windows during the first SSH scan, and support manual guidance
for every detected Linux distribution. Exact distro profiles may automate
actions only after they are reviewed and validated; unknown profiles stay
manual-only. For classic VNC/RFB, report the detected host sound server but do
not offer a PulseAudio install action without a supported VNC audio transport.

Implement all findings in [AUDIT.md](AUDIT.md). Preserve the existing egui entry points, SSH transport, credential store and optional-profile compatibility. File transfers require an explicit click. Service Manager selects scan, automation and manual instructions using the detected OS. Target Debian, Ubuntu, Fedora, Rocky/Alma, openSUSE, Arch and Alpine first, followed by additional Linux families using the same capability table. Unknown variants get a precise explanation and safe manual next steps. Windows gets read-only inventory and reviewed automation for supported editions and explicitly validated, installed VNC products. Never advertise blanket support from the OS name alone.

No new background file transfer, custom audio transport, third-party installer downloads, firewall changes, distro upgrades, or service mutations on real systems for testing. The designated SSH PC is for compiler checks. Commit and push product changes from the workstation, then fetch and pull with fast-forward only in the remote checkout before running `cargo check --locked --all-targets`. Keep the SSH address out of repository material. The workspace compilation invariant allows Cargo check only. Request an explicit override before running builds or Cargo test. Run shell/fixture checks independently when practical. A compile-checked test is not an executed test.

The referenced Rust paths below are relative to `server_launcher_rust/`. Review corresponding files in `server_launcher_windows/` once for affected features and preserve its platform-specific code. Run `git diff --check` and inspect changed Rust files with rustfmt without introducing repository-wide formatting churn. Record Executed, Static only or Not executed with each result. An action is eligible for automation only after its disposable VM matrix passes.

## 1. Validate plans and remove dead code — D1, T2 (M)

**Ponytail rung:** delete the unused code and reuse fixtures.

1. In `src/remote.rs`, confirm all references to `ssh_probe_output_with_stdin_stream` and `recv_chunk` with `rg`. Delete the unused functions and imports. Preserve the live timeout and output limits.
2. In `src/remote_desktop/setup/plan.rs`, remove the four obsolete dead-code attributes after confirming live callers. In `src/remote_desktop/probe.rs`, remove the unused parameter and update its callers.
3. In `src/remote_desktop/setup/exec.rs`, extend the existing fixed-command and fake runner fixtures. Enumerate every allowed `build_plan` result and validate every step under root, passwordless sudo and password-required modes. Test refusal of shell operators, failure classification and between-step cancellation. Make the invalid TigerVNC plan fail the regression before changing it in milestone 2.
4. Verify no remaining dead helper references and run the common shipping gates. Keep formatting edits scoped to files touched. CI should check the same crate and include the separate Windows crate when it ships independently.

Acceptance: compiler warnings from D1 are gone and validation covers action plans. Commit `refactor(remote-desktop): remove unused SSH streaming path` and `test(service-manager): validate approved action plans`. Roll back separately if a target-specific caller or fixture was missed. Risk low.

## 2. Make uninstall narrow and verifiable — S1, S2, S3 (L)

**Ponytail rung:** reuse the action plan/executor and delete implicit purge/autoremove.

1. In `src/remote_desktop/setup/plan.rs::build_plan`, replace the TigerVNC shell chain with individually reviewed commands. Use fresh inventory to name affected service/session, display, owner and PID, and require session-loss confirmation in `src/remote_desktop/probe.rs`. Stop the exact service or owned VNC session and disable its matched enabled unit. Treat already stopped/absent as explicit idempotent outcomes. Refuse to terminate an unidentified or mismatched process.
2. Select a targeted remove step from a verified package profile. For a broken/missing xrdp unit, derive removal eligibility from package evidence and separately verify matching processes and listeners. Preserve the other protocol and desktop packages. Default to remove without purge or autoremove. Leave both unchecked if offered, with independent review of actual effects. Skip autoremove when dependent-package impact cannot be established.
3. In `setup/exec.rs::run_approved_plan_with`, use step-specific timeouts that cover the configured package lock wait. Keep stdin-only sudo and bounded redacted output. Include the failing step and completed steps. When remote outcome is uncertain, force rescan before the next mutation.
4. In `probe.rs`, retain a single in-flight action and cancel-after-step semantics. Run package/listener verification after removal, distinguish partial failure from success, and transition to Not installed only with fresh evidence. Preserve existing credential references unless the user explicitly forgets them.
5. VM tests per enabled distro: installed/stopped, active xrdp and VNC, absent/broken units, another VNC owner, no sudo, wrong sudo, root, lock contention, failed remove, between-step cancellation, purge off/on and unrelated package preservation. Validate the plan and executor with fake runners before VM mutation.

Acceptance: recorded VM output includes the verified transition, exact failing step for errors, and preserved unrelated packages. Commit `fix(service-manager): verify targeted desktop service removal`. Roll back by disabling the new automated uninstall entry and keeping reviewed manual instructions. Risk high because active sessions and packages are affected.

## 3. Identify the OS first and share its capability profile — O1, O2, U1 (L)

**Ponytail rung:** reuse the inventory model and use native OS tools. Implement Linux and Windows as separate commits.

1. In `src/remote_desktop/setup/detect.rs::scan`, use existing SSH timeout helpers for a short exact-match `uname -s` probe. If authentication or transport fails, report it directly. If OS is unrecognized, try a bounded noninteractive PowerShell probe that works from Windows OpenSSH cmd.exe. A clean unsupported result should distinguish unknown OS from SSH failure.
2. On Linux, obtain `ID`, `ID_LIKE`, `VERSION_ID`, the live init system and package manager before using the detailed scan. In `setup/model.rs`, represent family, init, capabilities and unknown results. Use one small table for Debian/Ubuntu APT, Fedora/RHEL DNF or YUM, SUSE Zypper, Arch Pacman and Alpine APK with verified packages and units. Match explicit IDs before ID_LIKE. Keep defaults conservative for derivatives and distributions with additional management models. Reuse `setup/scripts/detect.sh` for listener/process discovery with POSIX sh, predictable locale, bounded output and honest missing-tool fallbacks. Validate each package name, init pairing and install/remove flags against official distro docs and VMs before enabling mutations.
3. Use a single inventory PowerShell command with `-NoProfile -NonInteractive -EncodedCommand` and UTF-16LE encoding. Collect edition, TermService, effective RDP setting and policy, configured TCP port and current listen state, common installed VNC services and their listeners. Mark Windows Home RDP-host capability unsupported. In `setup/exec.rs`, use allowlisted fixed PowerShell action templates only for validated Windows editions, elevation and exact vendors. Keep RDP enable/disable/start/stop separate and reviewed, with a fresh rescan. Keep vendor install/update/remove manual where no signed package, exact service mapping and repeatable VM validation exist. Avoid automatic firewall changes. [Microsoft RDP host support](https://learn.microsoft.com/windows-server/remote/remote-desktop-services/remotepc/remote-desktop-allow-access)
4. In `setup/manual.rs::instructions` and `setup/plan.rs::build_plan`, use that same detected profile for labels, fixed actions and manual steps. Unknown tools or releases get actionable guidance without guessed commands. In `probe.rs`, drive action availability from these capabilities. Replace the dead bind action with an explicit link to platform-specific manual instructions until a reviewed and verified bind operation exists. Keep password setting manual unless a native stdin-based supported flow is verified. Keep the VNC authentication test separate from handshake-only checks.
5. Exercise fixture parsing with empty installs, installed/stopped, running, manual VNC, both protocols, non-root and sudo variations, BusyBox missing tools and SELinux. Run the corresponding disposable targets. Windows tests cover Home/Pro/Server, cmd.exe and PowerShell default shells, denied privilege, custom port, conflicting policy and unknown VNC vendors.

Acceptance: all target OSes identify before detailed scan, show distinct unknown states, and expose only working manual and reviewed automatic actions. Commit `feat(service-manager): select Linux profiles after OS detection` and `feat(service-manager): inspect and manage supported Windows desktop services`. Roll back a profile or action in isolation by disabling its capability. Risk high for mutations and medium for inventory.

## 4. Prompt for clipboard files in the viewer — C1 (L)

**Ponytail rung:** reuse the existing RDP file transfer, notice and SSH upload paths. Add native file-list reading only where feasible and independently verified.

1. In `src/remote_desktop/viewer.rs`, reuse the current notice anchor or place a button notice at the top center of the viewer viewport. When a new RDP file offer arrives, show “Download copied file” or a plural/count variant. Clicking opens the existing destination picker and uses `Input::DownloadClipboardFiles`. Dismissal and picker cancellation write nothing.
2. In `src/remote_desktop/rdp_clipboard.rs` and `rdp.rs`, associate an offer generation with the session. Clear the prompt when the offer is replaced, withdrawn, dismissed, or the session disconnects. Gate file transfer on clipboard direction, connection and view-only state. Preserve filename sanitization, limits, safe creation and cleanup of partial writes. A count alone cannot identify two different equal-sized offers.
3. In `clipboard_sync.rs` and `viewer.rs`, detect new local file offers only in the focused viewer. Show “Upload copied file” with a count. Reuse the current RDP file-offer path or the SSH upload path when the latter is explicitly selected and supported. Ask for confirmation before exposing paths/file contents. Use Windows native file-list clipboard and validate file URIs under Linux X11 and Wayland. On clients without reliable native file-list access, retain picker/drag-drop and show which method is available. Respect text/image behavior, prevent repeated notices and ignore file offers from earlier sessions.
4. Test two same-count offers, clipboard disable while a prompt is open, repeated focus, cancel, stale transfers, filenames and collisions, remote rejection, and partial failure. In Windows RDP and xrdp sessions manually verify both directions, and verify TigerVNC text/SSH upload without claiming classic VNC file clipboard.

Acceptance: prompt appears once at the top center on supported file offers and transfer starts only after the user acts. Commit `feat(remote-desktop): prompt before transferring clipboard files`. Roll back the automatic detection while retaining existing explicit pickers. Risk high for inadvertent disclosure or destination writes.

## 5. Manage supported session audio — C2 (L)

**Ponytail rung:** use native xrdp audio modules and reuse the existing RDPSND/CPAL client. Use separate server and client commits.

1. In `setup/model.rs`, `setup/scripts/detect.sh`, `setup/manual.rs`, `setup/plan.rs` and `probe.rs`, add an xrdp audio capability based on detected PulseAudio or PipeWire and the available, compatible distro package. Distinguish host package install from module activation in the logged-in remote desktop session. Show installation, session activation and restart/relogin requirements separately. Add a reviewed install/start flow for available modules and a platform-specific manual path for missing packages. Never run a separate root audio daemon for a user session or silently build against host libraries. [PulseAudio modules](https://github.com/neutrinolabs/pulseaudio-module-xrdp) · [PipeWire module](https://github.com/neutrinolabs/pipewire-module-xrdp)
2. For TigerVNC, show whether a host sound server is available and disclose the actual per-server transport capability. Classic RFB in this client has no audio channel. Do not make package presence look like remote playback. Offer installation/start only when an installed VNC product and the client both support a verified audio path.
3. In `rdp.rs::SharedPlayback`, trace channel negotiation, advertised/selected formats, wave receipt, device-open and backend errors. Propagate one bounded viewer status per meaningful change. Preserve audio Off and microphone opt-in. Use Windows as a positive control, then xrdp with each supported sound stack and module absent/present. Review output device failure and no negotiated formats separately.
4. Confirm actual audible output, keep client and server hypotheses separate, and test reconnect and silent sessions. Enabling audio should need no extra install step when the matching module is already active.

Acceptance: supported xrdp sessions play audible audio, failed stage is actionable, and VNC shows the capability the selected implementation actually provides. Commits `feat(service-manager): detect and install xrdp session audio` and `fix(rdp): report audio negotiation and output status`. Roll back the Service Manager action independently of playback. Risk medium.

## 6. UI consistency and release documentation — U2, T1, T2 (M–L)

**Ponytail rung:** reuse theme tokens, current widgets and existing docs.

1. In `src/remote_desktop/ui_kit.rs` and `probe.rs`, use active palette surfaces and semantic text colors across protocol and service controls. Preserve borderless resting treatment and keyboard focus rings. Verify modal stacking and Esc, action progress, scroll bounds, pinned controls, narrow windows, 150%/200% DPI and keyboard traversal. Capture actual app screens in Nocturnal Command, another dark theme and at least two light themes. Exercise every supported status in all eight themes with fixtures or real app states.
2. Update README Remote Desktop and `docs/remote-desktop/{SERVICE_MANAGER,DESIGN,TESTING}.md` after each validated feature lands. Remove stale support claims and obsolete action guidance after preserving any still-current history. Include the OS/action matrix, audio prerequisites, prompt behavior, native clipboard limitations and manual equivalents. Preserve license notices and document optional dependencies.
3. Re-run the baseline and new checks. For each platform/OS, record tested revision, command and outcome. Measure idle CPU/RSS, scan footprint and 30-minute dual-viewer behavior on equivalent workloads before and after. Document unavailable validation and keep unverified sensitive actions gated.

Acceptance: screenshots and keyboard checks cover the recorded matrix, README matches the emitted controls, and comparable idle measurements show no meaningful regression. Commit `fix(remote-desktop): use theme colors across protocol settings` and `docs(remote-desktop): publish verified service and session support`. Roll back visual adjustments independently from backend or docs. Risk low to medium.
