# Installer current state

Baseline: Rust client on `vnc/rdp` at `78861f3`. Static review. No package changes or desktop connections were run.

## Code map and behavior

- `remote_desktop/setup/detect.rs::scan` probes `uname -s`, then encoded PowerShell when Linux is absent. The selected inventory script emits framed records. Linux reports os-release ID/version, init, package manager, services, listeners, desktop session names and limited audio evidence. Windows reports OS build, edition and service/listener evidence. `model.rs::parse_inventory` decodes these into `ServiceInventoryReport`.
- `setup/plan.rs::build_plan` selects APT/systemd plans, generic Linux package plans, OpenRC xrdp lifecycle or Windows service actions. `manual.rs::linux_packages` maps distro ID and manager to package names without checking releases. Generic install typically installs a package and leaves configuration/start to the user. APT audio is already partially implemented, using a host audio stack hint and matching package candidate.
- `setup/exec.rs::run_approved_plan` dispatches approved steps, validates fixed tokens, quotes arguments and checks exit status. Sudo uses noninteractive checks and masked password input via `modals.rs::render_sudo_modal`, then passes sudo input on stdin. SSH transport is separate: `remote.rs::build_ssh_command` still uses SSHPASS for some hosts. New provisioning must avoid that path. `setup/history.rs` is action history, not package or file ownership tracking.
- `remote_desktop/probe.rs` owns the existing Service Manager UI and worker event handling, action review, rescan, listener-derived port selection and tunnel checks. Profile fields live in `config.rs`; keep existing port and tunnel settings and update them only from verified results. Reuse theme tokens and modal patterns in `theme.rs` and `modals.rs`.
- Existing planner, parser, executor and probe fixtures provide starting points. The existing `SERVICE_MANAGER.md` and audit document describe previous fixes and runtime limits.

## Uninstall investigation

Static only, confirmed historical cause: the TigerVNC plan generated an argument containing shell chaining. The fixed-command validator rejected it before SSH execution. See audit S1/S2. The current APT planner already uses targeted removal without chained purge or autoremove. Do not reapply that fix.

Static only, confirmed current gates: active or ambiguous TigerVNC ownership requires stopping sessions and rescanning. xrdp requires known state, stops units before removal, and can fail when a hardcoded companion unit is missing. The executor stops on nonzero status and the UI rescans. The reported runtime xrdp failure remains a hypothesis until a disposable VM reproduces it. Capture the first failing step and distinguish service absence, privilege failure, lock wait and stale inventory. No disposable target was provided, so reproduction was not executed.

## Gap matrix

P = Partial, M = Missing, U = Implemented, untested, — = N/A. No runtime support is asserted. Rows cover the chart releases; existing profiles generally do not enforce those release boundaries.

| OS / chart releases | OS | XFCE | XRDP | RDP session | TigerVNC | VNC session/service | Audio | Uninstall | Scan |
|---|---|---|---|---|---|---|---|---|---|
| Ubuntu 22.04 / 24.04 / 26.04 | P | P | U | P | U | P (session, mapping, password and :1 lifecycle actions; compile-checked, not VM-tested) | P | U | P |
| Debian 12 / 13 | P | P (experimental APT plan) | U | P (experimental guarded `.xsession`) | U | P (session, mapping, password and :1 lifecycle actions; compile-checked, not VM-tested) | P | U | P |
| AlmaLinux 8 / 9 | P | P (experimental XFCE discovery) | P | P (experimental `.Xclients`, runtime handoff checked) | P | P (version-aware config, mapping, password and :1 lifecycle; compile-checked, not VM-tested) | M | P | P |
| Rocky Linux 8 / 9 | P | P (experimental XFCE discovery) | P | P (experimental `.Xclients`, runtime handoff checked) | P | P (version-aware config, mapping, password and :1 lifecycle; compile-checked, not VM-tested) | M | P | P |
| Fedora supported releases | P | P (experimental DNF5 discovery) | P | P (experimental `.Xclients`, requires installed handoff check) | P | P (mapping, XFCE config, password and :1 lifecycle actions; compile-checked, not VM-tested) | M | P | P |
| CentOS Stream 9 | P | P (experimental XFCE discovery) | P | P (experimental `.Xclients`, runtime handoff checked) | P | P (version-aware config, mapping, password and :1 lifecycle; compile-checked, not VM-tested) | M | P | P |
| Oracle Linux 8 / 9 | P | P (experimental XFCE discovery) | P (developer EPEL) | P (experimental `.Xclients`, runtime handoff checked) | P (AppStream) | P (version-aware config, mapping, password and :1 lifecycle; compile-checked, not VM-tested) | M | P | P |
| openSUSE Leap / Tumbleweed | P | P (experimental on Leap 16.0 and Tumbleweed) | P | P (experimental `.xsession`, runtime handoff checked) | P | M (session lifecycle is manual-only) | M | P | P |
| Arch rolling | P | P (experimental XFCE group) | M | M | P | M | M | P | P |
| Alpine stable | P | M | P | P (experimental handoff-checked session file) | P | M | M | P | P |
| Amazon Linux 2023 | P | M (manual GNOME) | M | M | P (experimental) | P (manual) | M | P | P |
| Kali rolling | P | P | P | P (experimental Xsession) | P | P (startup file only) | P | P | P |
| Gentoo rolling | P | M | M | M | M | M | M | M | P |
| Windows Server 2019/2022/2025 / 11 Pro | P | — | P (reviewed Enable/Disable, VM untested) | — | P (service actions/manual install) | — | Native RDP | M | P |

OS marked P means identity evidence exists without exact release resolution. Scan marked P means host/protocol inventory without the full component table. Generic package operations do not provision desktop sessions. Windows RDP Enable/Disable plans compile and have post-action scan checks, but have not run on a Windows VM. Windows VNC package installation remains manual.

The Debian XFCE and XRDP session cells are P because the planner has listed-release APT plans and the session action checks the installed handoff and preserves existing startup files; these paths have not been verified in a Debian VM. Compile-checked planner coverage covers Debian 12/13 and rejects Debian 11.

The Debian/Ubuntu VNC scan reports read-only evidence for the exact `tigervncserver@:1.service` template/instance, mapping-file validity and owner category, owner-only password-file readiness, and explicit localhost settings. Separate reviewed actions can create a missing mapping and session configuration, set a missing password for a regular SSH user, and start/stop/restart only display :1. Start/restart verify the active unit, localhost listener and tunneled handshake; Stop verifies the unit is inactive. Planner and parser fixtures compile, but no remote inventory, password action, service action or VNC login was executed. Fedora 44/45 use the same checks for `vncserver@:1.service`. Listed AlmaLinux/Rocky/Oracle 8/9 and CentOS Stream 9 now share the guarded RPM path: the detected TigerVNC version selects legacy `~/.vnc/config` or XDG `~/.config/tigervnc/config` and matching password path, while mapping, unit, listener and tunnel checks remain mandatory. Executed a local temporary-home smoke check with stub binaries for both RPM config paths and existing-file refusal; planner fixtures compile-check only. No RPM-family scan, password action or server VNC action has run on a VM. Fedora package metadata confirms `tigervnc-x11-server` and `vncserver@.service` ([Fedora 44](https://packages.fedoraproject.org/pkgs/tigervnc/tigervnc-x11-server/fedora-44-updates.html), [Fedora 45](https://packages.fedoraproject.org/pkgs/tigervnc/tigervnc-x11-server/fedora-45-updates.html)).

## Reuse

Keep inventory framing, the approval and sudo UI, worker events, listener selection and tunnel verification. Replace distro package switches with the registry after equivalent behavior is covered by fixtures. Extend the executor with typed operations instead of broadening the shell-string parser. Keep ownership and rollback state separate from action history. Generate the Manual view and action previews from the same plan data.

## Progress since baseline

- The Manual tab's OS reference selector expands each registry release, shows registry-backed priority/difficulty, service names, init system, RDP audio pipeline, support levels and notes, and generates RDP/VNC guides through the existing manual builder. Registry schema validation requires the metadata; UI rendering and DPI behavior remain unreviewed.
- Windows OS build detection now uses the product-name match together with the build number, allowing build 26100 to resolve to Windows 11 24H2 or Windows Server 2025 without confusing the editions. Microsoft release records confirm the shared build; this path is fixture-compiled but not VM-tested.
- XRDP systemd inventory now reports the listener unit and optional session-manager unit separately. The uninstall plan refuses unknown unit/process states and creates individual stop/disable steps only for confirmed units, so a missing `xrdp-sesman.service` no longer makes `systemctl stop` fail before package removal. Post-removal verification also requires both services known inactive and disabled. Planner/parser coverage is compile-checked only; no disposable VM uninstall was executed.
- VNC post-removal verification now fails closed if the rescan cannot confirm listener, server-process and inactive/disabled service state, even when the package query says the package is gone. Verification fixtures compile-check only; no live VNC removal was performed.
- Windows RDP now has reviewed Enable and Disable actions for listed non-Home releases. Both require an elevated SSH session and reject a Group Policy managed connection setting. The scan reads TermService startup mode; Enable verifies automatic startup, running service, RDP enabled and NLA, while Disable verifies disabled startup, stopped service and RDP disabled. The action does not change firewall rules. OpenSSH remains status-only and must already be installed, running and reachable. This verification change is compile-checked; Windows VM execution and network reachability remain untested.
- Listed Fedora 44/45, AlmaLinux/Rocky/Oracle 8/9 and CentOS Stream 9 now share an experimental regular-user XRDP session setup path. Inventory recognizes `.Xclients` and symlinks as existing session state. The action only creates `.Xclients` if no supported startup file exists and the installed xrdp/Xsession files confirm that handoff. Runtime desktop login remains unverified.
- Listed openSUSE Leap 16.0/16.1 and Tumbleweed now have an experimental regular-user XRDP session action. It checks that xrdp's installed startup script sources an installed SUSE Xsession which contains the `~/.xsession` handoff before creating anything. Runtime desktop login remains unverified.
- Debian 12/13 and Ubuntu 22.04/24.04/26.04 now have a guarded TigerVNC password action for the regular SSH user. It sends the confirmed secret over stdin, creates the version-specific owner-only file without replacement, and requires a post-action scan to confirm safe metadata. Service Start/Restart verify a localhost listener and tunnel handshake; Stop requires an inactive unit. Remote all-targets Cargo checks pass; these actions remain unverified on a disposable VM.
- openSUSE Leap and Tumbleweed VNC session setup is Manual only because the documented one-time socket and persistent desktop-managed session models do not fit the generic mapped TigerVNC unit. Manual guidance provides read-only unit and listener discovery and loopback/SSH-tunnel cautions. The planner now blocks every automated action for registry protocols marked Manual only; the UI badge names that limit. Compile-checked on the SSH PC at `16df9d2`; no openSUSE VNC host was used.
