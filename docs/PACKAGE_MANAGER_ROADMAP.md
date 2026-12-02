# Package browser and download manager

Implementation handoff for the Windows and Linux desktop apps. Baseline reviewed at `bb61b14a`. **Ship WinGet, APT, DNF4 and DNF5 as four independently verified backends.** Keep existing Pacman installation available throughout. Extend Linux coverage by installed backend and capabilities. A distribution name alone cannot establish which operations its package system supports.

## Open fixes from the audit at `29876dd6`

The native package browser now accepts DNF4 colon-delimited rows and DNF5 padded, tab-delimited rows. Fedora DNF5 5.4.8.0 returned matching rows for `curl`. DNF4 returned the expected installed `htop` row with repositories disabled. Both still need a launcher UI check.

The active WinGet job has a Cancel button that sends one cooperative console signal to its job process group and waits for WinGet to exit. WinGet owns download cleanup and installer behavior after handoff. Pause queue holds waiting jobs. Verify active WinGet cancellation on Windows before advertising it as tested.

The local DNF job runs a cancellable download-only phase before the native install. Cancel stops that phase and prevents the RPM transaction. The final install uses the native cache. Managed download cleanup and pause/resume are still open.

Completed installs offer an Uninstall action with confirmation. The removal runs in the same local queue and its outcome appears in Completed. Uninstall from the main Apps list and remote uninstall still use their existing routes.

On a remote Linux host, Apps → Install opens an SSH terminal for an exact package ID and uses the host’s APT, DNF, or Pacman. Native prompts handle authorization and confirmation. Refresh the remote inventory after the terminal operation completes. Verify on disposable hosts before release.

Linux desktop rows offer Uninstall when RPM, dpkg, or Pacman reports one installed owner of the system desktop file. The worker checks ownership before removing the package. Local privileged installs and removals use the Polkit prompt, or configured sudo askpass when Polkit’s launcher is unavailable. Remote operations can prompt for sudo in the SSH terminal.

Record runtime results for WinGet, APT, DNF4 and DNF5 before checking off the managed-transfer items below.

- [ ] **Pause and resume an active download.** Follow sections 2 and 3. Pause mid-transfer, confirm the byte count stops, reopen the launcher and resume from the saved offset on a range-capable source. Verify the final package checksum.
- [ ] **Cancel an active or paused download and delete its partial files.** Follow section 3. Cancel after one dependency finishes and another is partially downloaded. Confirm the installer never starts, every job-owned payload is removed and another job's files survive. A deletion failure must remain visible as **Cleanup pending** until retry succeeds.
- [ ] **Include uninstall in Download Manager history.** Follow section 4. Confirm removal from the installed-app list, details panel or an exactly matched search result. Verify each route creates one job, records its outcome against the correct package and host, and refreshes inventory after success.

## Start here

Open the following paths under **both** `server_launcher_windows/src/apps/` and `server_launcher_rust/src/apps/`. At the baseline, `install.rs` is identical. The other modules have platform-specific differences. Apply matching edits to common logic and review each platform integration independently.

| Current entry point | What the next developer needs to know |
|---|---|
| `install.rs` — `Manager::{detect,search,install}`, `package_row`, `search_packages` | Windows assumes WinGet exists and parses printed column positions. APT and DNF search leave version blank. DNF keeps architecture in the install ID. Pacman uses repository text as detail. Deduplication by ID can merge distinct candidates. |
| `PackageInstaller`, `start_next`, `finish` | Install jobs carry a job ID, package ID and provider. Selection uses package IDs and completed installs have capped in-memory history. One native subprocess handles download and install. Pausing holds the queue. Native WinGet supports a cooperative cancellation request. Managed transfer controls and durable state are still open. |
| `actions.rs::stream_command_output`, `model.rs::AppsEvent`, `mod.rs::poll_events` | PackageFinished carries the install job ID and outcome. Other Apps actions still use generic task events. Extend job-specific events for managed transfers and uninstall history. |
| `install.rs::{render,result_columns,download_panel}` | The results header and rows share a painter. Icons are matched against installed inventory by ID. The side panel starts at a screen-width threshold of 900 points. The existing backdrop calls `modals::modal_backdrop`. |
| `ui.rs`, `mod.rs`, `windows.rs::run_uninstall`, `linux.rs::run_uninstall`, `remote.rs` | Existing installed-app actions include confirmation, platform dispatch and remote uninstall. Preserve these entry points and existing sources. Keep local downloads tied to this PC when switching hosts. |
| Existing tests at the bottom of `install.rs` | Retain parser, validation and queue coverage. Extend with the cases below. Each OS has its own Cargo manifest and release directory. |

## 1. Establish the backend contract first

Make one vertical slice per provider before polishing the UI. Use a disposable VM with one ordinary package and one package with a missing dependency. Record exact OS, architecture, package-manager version, source, package/version, solver output and installed state. Obtain a candidate from a configured trusted repository, resolve the whole transaction, download halfway, pause, resume, cancel, repeat to completion, disconnect the network, install, then uninstall. Record byte offsets, digest, files left on disk, exit codes and installed inventory. A provider passes managed mode only after this slice works. Keep the existing native install action available for packages that require provider-managed delivery and label its capabilities before launch.

| Backend | Implementation order and provider-specific gates |
|---|---|
| **WinGet** | Probe actual WinGet availability and runtime API version. Prefer structured catalog results with source, exact ID, version, scope, locale and architecture. Resolve the applicable installer and dependencies through trusted catalog metadata. First prove the staged handoff with a standalone MSI. Use BITS for the approved installer URL, save the BITS job GUID, call Suspend/Resume/Cancel, and Complete before verifying the staged file. Match its SHA-256 to the selected installer manifest. Install the verified MSI using Windows Installer, retaining manifest requirements, elevation, logging and reboot exit codes. Keep WinGet inventory/uninstall correlation. Extend separately for MSIX and EXE only after proving signature, arguments, dependencies, agreements, inventory registration and offline execution. Web bootstrappers, Store delivery and unsupported installer types use the explicitly labelled native path. Running ordinary WinGet install by ID after staging can download again. Use a network-disabled test to catch this. WinGet progress or cancellation alone does not prove byte-resume support. [WinGet API](https://github.com/microsoft/winget-cli/blob/master/src/Microsoft.Management.Deployment/PackageManager.idl) · [WinGet download](https://learn.microsoft.com/en-us/windows/package-manager/winget/download) · [BITS cancellation and incomplete cleanup](https://learn.microsoft.com/en-us/windows/win32/api/bits/nf-bits-ibackgroundcopyjob-cancel) |
| **APT** | Probe apt-get and apt-cache. Use libapt's candidate and dependency solver, including enabled repositories, pinning, multiarch and installed versions. Bind results to package, architecture and candidate version. Obtain artifact URI, size and SHA-256 from authenticated Packages indexes. Keep the complete solver manifest. Stage archives in a job-private directory with the expected APT archive names. Test an exact-version apt-get install with a private archive cache, --no-download and --no-remove under normal package authorization. Recheck candidates, dependencies and hashes immediately before invoking it. A changed plan goes back to review. Test Debian and Ubuntu separately with already-cached, missing-dependency and held-package cases. [APT options](https://manpages.debian.org/bookworm/apt/apt-get.8.en.html) |
| **DNF4 and DNF5** | Detect installed major/backend explicitly. Use libdnf/hawkey for DNF4 and libdnf5 for DNF5, or the corresponding supported machine-readable interfaces. Resolve a transaction against enabled repositories and the installed RPM database. Keep each dependency's name, epoch, version, release, architecture, repository, location and checksum. Download the resolved RPMs into the job. Recheck the solver transaction and RPM signatures with native trust policy, including local-package signature checks. Install the complete local set under the native transaction lock with network repositories disabled. Reject unexpected erasures, substitutions, missing keys and missing dependencies. Test DNF4 on a supported RHEL-family VM and DNF5 on Fedora. Cover modular filtering where supported, multilib, a missing download plugin, and interruption during transfer. DNF4 and DNF5 have separate command contracts. [DNF4](https://dnf.readthedocs.io/en/latest/command_ref.html) · [DNF5 download](https://dnf5.readthedocs.io/en/latest/commands/download.8.html) |
| **Other Linux systems** | Preserve Pacman exact-ID native install first. Add managed Arch transactions using libalpm dependency resolution, package signatures and a tested complete local transaction. Next cover openSUSE/libzypp and Alpine/apk with the same gates. Detect Flatpak as a separate source on immutable desktops. Add native source adapters for rpm-ostree, Nix, Snap, Gentoo and other requested environments as available, respecting generations, deployments and reboot semantics. Probe role support per backend. Where no adapter exists, show the detected system and a useful availability message. Never run another distro's installer because its binary happens to be on PATH. Record managed, native-only, unavailable or untested per operation in the README. |

**Implementation decision for Linux transfers.** Use one streaming HTTP transfer implementation for repository artifacts whose identity and strong checksum the resolver has established. Preserve mirror, proxy, TLS and repository authentication requirements. Start with HTTPS sources and authenticated repository metadata. For a source requiring a native transport the app cannot reproduce, use its native path. Keep URL credentials and authorization headers out of job logs and persisted metadata. Fetch fresh credentials when resuming.

## 2. Replace the queue with identifiable operations

1. Keep view state in `PackageInstaller`. Extract job state and transitions into a sibling `apps/package_jobs.rs`. Keep OS-only calls behind the existing target configuration. Avoid reorganizing all of Apps. Reuse installed crate dependencies for serialization, temporary files and SHA-256 where available.
2. Store a generated job ID, local host identity, operation (install/remove), backend, source, exact package identity/version/architecture, display name, phase, artifact list, durable byte offsets, total bytes if known, failure reason and attempt number. Store selection by package identity. Deduplicate live jobs by host, source, package, architecture and operation. Reject conflicting install/remove for the same identity.
3. Give one scheduler ownership of transitions. Workers send events with job ID and attempt number. Drop stale events. Use a command channel for pause, resume, cancel and retry. Start with two concurrent fetch jobs and one native package mutation per host. Existing updates and uninstalls must use that same mutation gate. Let the OS retain its own package locks. Handle external lock contention with a visible waiting/retry state.
4. Drive scheduling and polling from the application update loop, including while the dialog is closed or another tab is open. UI only submits commands and renders snapshots. Close hides the dialog. Escape closes the innermost view and restores focus. Neither action cancels a job.

| Phase | User action | Required worker acknowledgement |
|---|---|---|
| Queued or resolving | Pause holds dispatch. Cancel removes this job. | Invalidate any late resolution result. Release reserved slots. |
| Downloading | Pause this transfer, or cancel and discard it. | Show Pausing/Cancelling immediately. Report Paused only after reads stop and offsets are durable. |
| Paused or interrupted | Resume the same validated artifact, or cancel. | Reopen and validate the partial before appending. Show actual starting offset. |
| Verifying or ready to install | Cancel before native handoff. | Scheduler atomically grants either cancellation or native handoff. Winning cancellation prevents installation. |
| Installing or uninstalling | View details and native prompts. | Record native transaction outcome, restart requirement and inventory reconciliation. Avoid force-killing an active system transaction. |
| Cleanup pending | Retry cleanup. | Mark Cancelled only after all job-owned payloads and provider temporary files are gone. Keep deletion failures visible. |
| Failed, succeeded or cancelled | View details. Retry eligible failures as a fresh attempt. | Distinguish user cancellation, already installed, denied elevation, disk full, signature failure and reboot required. |

**Bulk controls.** Pause all holds queued work and pauses every eligible active fetch. Resume all releases eligible holds. Cancel all previews affected jobs and deletes their partials. List any native installations already applying. Implement Stop as “Stop after current installs” only if that distinct behavior is provided and explained. Omit a duplicate Stop action if it would do the same thing as Cancel. Clearing completed history only clears history.

## 3. Implement durable transfers and deletion

1. Use a per-user application data journal and a private staging root. Generate directory and artifact file names internally from validated IDs. Persist a schema version. Write journal updates via temp file, flush and atomic replacement. Serialize writers across launcher instances. Refuse symlinks, junctions and path traversal at file-open and deletion time. Keep system package caches, user Downloads and other jobs outside cleanup scope.
2. For HTTP, write sequentially to an artifact-specific partial. Use identity content encoding, record verified source identity, strong ETag when available, expected length and digest. On resume request bytes from the on-disk checkpoint with Range and a matching If-Range validator when available. Append only on a valid 206 whose Content-Range starts at that offset and has the expected total. If the server returns 200, restart from zero with visible status. For 416 verify the entire existing file against its expected size/hash before accepting it. On inconsistent metadata discard only that artifact and resolve again. Hash the entire completed file before the atomic rename. Limit streaming memory, set timeout/backoff, and wake blocked reads promptly on a user action. [HTTP ranges](https://www.rfc-editor.org/rfc/rfc9110.html#name-range-requests)
3. On Cancel, persist intent first, prevent new work, interrupt the transfer, await all job writers, close handles, cancel the exact provider job, then delete partials, completed staged dependencies and job-private temporary metadata. Verify absence. Retry sharing violations with bounded backoff and expose Retry cleanup. For BITS handle the documented partial-cleanup success code explicitly. Reconcile pending cancellations on launch before scheduling. A second Cancel is harmless. Keep a payload-free history entry.
4. On restart, reconcile journal, provider job and actual files. Truncate uncommitted extra bytes or rewind the checkpoint when a file is short. Restore interrupted transfers as resumable. Reconcile a previously applying transaction against native inventory/history before allowing retry. An ambiguous result requires review. Never automatically replay an installer after a crash.
5. At privilege boundaries copy verified payloads into installer-controlled staging with native protections and reverify there. Pass validated argument vectors. Never let an elevated process execute a command, read an arbitrary path, or follow a replaced link from a writable user journal. Preserve package signatures, repository trust, dependencies, provider agreements and OS elevation dialogs.

## 4. Integrate uninstall

Use the existing installed-app confirm flow for both the list and details panel. In search results show Installed and an Uninstall action only after exact source, identity, architecture and install scope match inventory. Preserve existing handling for Win32 registry entries, Appx, Flatpak and other sources. Route a confirmed removal into the same job history and mutation gate. Keep remote uninstall routed to its selected SSH host.

Show package name, installed version, source, target and native solver impact in the confirmation. For APT default to remove and retain configuration. For DNF preview dependency removals and use the same resolved transaction. For WinGet use a uniquely matched installed ID and scope. Block protected/essential package removal and require review if the preview changes. Keep user data unless a separate existing action explicitly requests deletion. After completion refresh inventory for that host, restore selection if still present, update the search row and permit reinstall. A declined prompt leaves inventory intact.

## 5. Build the reference layout in egui

Image 1 shows a small queue box near the top of a large shared surface, generic cube icons, an empty-looking query over populated results and disabled controls in an empty queue. Image 2 gives the browser and manager distinct surfaces, connects each action to a package, and keeps the footer easy to find. Match those relationships at native app scale.

| Area | Coding instructions |
|---|---|
| Shell | Compose two sibling frames in one modal layer. Allocate the available rectangle once. Use a roughly 70/30 split with a 10–12 point gap, browser minimum 540 points and manager minimum 280. Cap the group around 1120 points and the height to viewport minus 32. Align bottom edges. Clip each scroll body separately. Below the minimum combined width, open the manager as a replacement sheet with Back. Keep the browser selection and scroll position. |
| Header and search | Single compact title row with package icon, title, manager toggle, then Close at the far right. Keep source label above the search entry. Only show a source selector when multiple usable sources exist. Keep search text visible after submit, add clear and Enter actions, disable Search during duplicate requests. Clear or explicitly label stale results when query changes. Ignore old search replies by generation. |
| Results | Sticky header and a scrollable body with identical column boundaries. Use 38–46 point rows with checkbox, 24–28 point package icon, name and optional description, ID, version and match. Whole row toggles once, including text. Store checked identities across scrolling. Header checkbox selects visible results. Footer gives selected count or exact ID, Close and Download and install. No ID re-entry. Collapse Match then ID into row details on small screens. |
| Icons | Reuse installed textures by source and exact ID. For new packages use trusted provider catalog imagery or local AppStream icons. Load off the UI thread, cache by source and package, limit file size and decoded dimensions. Use a consistent package glyph on failure. Use the same icon in the result and the job card. |
| Manager | Independent header, Active and Completed tabs, scrollable transfer cards and pinned footer. Each card shows name/version, phase, measured transferred/total bytes, progress and applicable controls. Compute rate from monotonic byte deltas and ETA only from a known total and positive rate. Unknown size gets an indeterminate indicator. Paused jobs show retained bytes. Empty state uses one sentence. Hide bulk controls when there are no eligible jobs. |
| Theme and focus | Use ThemePalette surfaces, borders, primary/secondary text, accent, accent text and existing danger treatment. Preserve contrast in light, dark and custom accents. Selected rows use accent tint plus checkmark. Provide keyboard focus rings, Tab/Shift-Tab traversal, Space to select, labels/tooltips for icon controls, and text for errors. Backdrop blocks pointer, wheel and keyboard input to underlying Apps. For actual blur, capture the underlying rendered content once on opening or resize, downsample and blur before compositing the modal. Check renderer support and use the existing dim fallback explicitly where unavailable. |

## 6. Commit and verification sequence

Make one focused commit per row. Keep native install usable between commits. Before each implementation slice, inspect callers and the two platform diffs. Follow the repository's commit/push/pull sequence for SSH checks. Use cargo check only. Do runtime verification from CI-produced binaries in disposable environments.

| Commit | Deliverable | Gate to proceed |
|---|---|---|
| 1 | Typed jobs, job events, scheduler, inventory identity | Two unrelated task completions and stale worker events cannot advance another job. |
| 2 | Journal, staging, transfer controls, cleanup | Throttled local fixture proves retained bytes, correct digest and zero payloads after cancellation. |
| 3 | WinGet/BITS staged MSI and native fallback | Real Windows standard-user session, UAC denial, paused relaunch, verified offline MSI install and exact removal. |
| 4 | APT managed transactions | Debian and Ubuntu resolve and install a dependency offline from staged archives. Test external apt lock and removal preview. |
| 5 | DNF4 and DNF5 integration, split into separate commits | Both major versions independently pass offline dependency install, signature rejection and uninstall. |
| 6 | Unified uninstall dispatch and history | Existing row, details and new search actions produce exactly one confirmation and one native transaction. Remote scope stays correct. |
| 7 | Browser and manager UI in both apps | Capture empty, selected, two downloading, paused, cancelling, failed, installed and completed states. Compare with Image 2 at 1366×768 and 1024×600, light/dark and 125–150% scaling. No clipping, horizontal scroll or footer jump. |
| 8 | Additional Linux adapters, one per commit | Publish a per-operation matrix with actual distro/backend versions and evidence. Preserve other sources in mixed environments. |
| 9 | README and release notes | Document controls, cleanup location, fallback behavior, tested coverage and known restrictions in plain language. |

**Repeat these regressions on every managed backend.** Pause at 25%, confirm bytes stop advancing, restart the app, resume and verify the final checksum. Cancel at 0%, mid-file, after one dependency completes, just before handoff and while paused. Repeat cancellation twice. Simulate an open file handle, disk full, expired URL, changed candidate, lost network, disabled range support and a late success event. Leave an unrelated sentinel file in another job and confirm it survives. Keep an external installation running and confirm cancellation leaves it alone. Close the dialog during two downloads and reopen it. Test install refusal, failed uninstall and retry. Record actual outcomes in the release checklist.

From the SSH checkout after pulling the committed implementation, run these in their respective directories:

```sh
(cd server_launcher_rust && cargo check --locked --all-targets)
(cd server_launcher_windows && cargo check --locked --release --all-targets --target x86_64-pc-windows-gnu)
```

Compilation checks types. The release gate for each advertised backend is the observed pause/resume byte offset, successful cleanup, offline installation, uninstall and screenshots on the native platform. Track any unverified combination explicitly.
