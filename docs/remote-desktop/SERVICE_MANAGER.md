# RDP/VNC service manager implementation notes

## Current boundary

The primary Rust client identifies the remote OS over SSH before running
inventory. Linux and Windows produce bounded `SLD/1` records. The client
reports service state, listener exposure, and protocol handshake separately.
The review dialog runs fixed commands on a background worker and rescans after
the action. APT package steps allow up to 60 seconds for APT locks and use a
five-minute command deadline. Cancellation takes effect between steps.

| Host profile | Reviewed actions currently exposed | Manual steps |
|---|---|---|
| Debian/Ubuntu with systemd and APT | xrdp install/start, start, stop, restart, update, and removal. TigerVNC package install, update and removal; create the SSH user's XFCE startup and a missing display `:1` mapping; set a missing VNC password for the regular SSH user; control display `:1` when the scan confirms its unit, password metadata, session, and localhost configuration. Start/restart require a post-action tunnel handshake. | Existing mapping edits, binding, and unrecognized unit setup. Other distros still need manual password setup. |
| Fedora/RHEL family or openSUSE/SLES with a recognized RPM package manager | Install and update the selected server package. Remove a stopped package after the scan confirms no matching activity. Start, stop and restart installed xrdp with detected systemd units. | Repository setup and per-user VNC configuration. |
| Arch with Pacman | Install or remove the TigerVNC package. Control an existing xrdp installation if the scan confirms its systemd units. | Review the AUR xrdp package and handle full system upgrades manually. |
| Alpine with APK/OpenRC | Install and update xrdp or TigerVNC. Remove either package only after APK's simulation matches the selected component's recorded package set; remove xrdp after OpenRC state is confirmed; start, stop and restart a detected xrdp service. | Per-user VNC setup and service lifecycle. |
| Windows OpenSSH | Start, stop and restart supported installed services with an elevated SSH session. RDP must be enabled before starting it. | Enable RDP, configure access, install or update vendor packages, and set VNC passwords. Windows Home cannot host Microsoft RDP. |
| Other or mismatched profiles | Inventory where the OS is recognized. | Follow the host's own service documentation. |

Automated package removal refreshes the inventory before execution and verifies
removal before reporting success. Debian and Ubuntu use noninteractive
`apt-get remove -y` with a 60-second dpkg lock wait. DNF, YUM, Zypper, Pacman,
and APK use their own package-manager removal commands. xrdp is stopped and
disabled first when systemd/OpenRC state is identified; an installed package
whose service unit is already missing can still be removed when scan state is
known safe. TigerVNC removal requires its process/session and service state to
be stopped before removal. APK additionally simulates the full dependency
transaction and blocks any unowned or shared package purge. Purge and autoremove are not requested. When no
reviewed automated install plan exists for a confirmed missing service, the
footer offers **Install manually** and opens OS-specific instructions; VNC
session actions stay disabled until installation is detected. The exposure
warning opens **Manual Steps**.

For Linux xrdp, Host Details displays the detected host sound stack. **Install
audio** appears when the matching APT module is available. The new remote
desktop session loads the module after sign-out and login. Host sound-stack
detection alone cannot establish session playback. VNC reports the absence of
an audio channel in the viewer. [xrdp PulseAudio modules](https://github.com/neutrinolabs/pulseaudio-module-xrdp) · [xrdp PipeWire module](https://github.com/neutrinolabs/pipewire-module-xrdp)

## Security and execution decisions

- Scans are read-only and start only when the RDP/VNC editor is shown or the user requests a rescan; results are cached briefly.
- The existing application has a session-level remote sudo password cache. Service actions do not reuse it. The review dialog uses an operation-scoped password with up to three attempts; cancellation is available between plan steps only.
- Do not start TigerVNC without a password. The Debian/Ubuntu setup action passes a confirmed password on stdin and does not save it in app state, argv, shell history, logs, or `servers.json`.
- Never alter host firewalls or cloud security groups. Prefer a verified loopback listener and SSH tunnel; do not claim a listener is private when evidence is incomplete.
- The legacy per-user VNC session dialog always passes `-localhost yes`; it no longer offers a public-listener toggle. Display values are limited to `:1`–`:99`, and custom geometry is validated before it is interpolated into the SSH command.
- Do not edit xrdp listen-address configuration until the installed version’s syntax and a backup/restore path are verified.
- Do not kill a manual VNC process unless a later action flow explicitly confirms its PID and owner.

## Backward compatibility

Rust keeps `ssh_hosts` and all existing keys; new protocol fields must remain serde-defaulted. Static inspection confirms the Python persistence writers do not preserve Rust-only configuration: `server_launcher.py:144–148`, `server_launcher_tui.py:240–244`, and `server_launcher_linux.py:245–249` write only `{"servers": ...}`; the Windows edition (`server_launcher_windows/server_launcher_windows.py:2361–2386,2461–2480`) expects and writes a legacy top-level list. Rust stores `ssh_hosts` and remote desktop settings in its top-level object (`server_launcher_rust/src/config.rs:288–297`) and per-host RDP/VNC profiles (`:103–106`). Editing and saving a shared file in a Python edition can therefore erase these fields; the Windows edition may also fail to load the Rust object before saving its own list. Python files are out of scope here; do not edit and save the same config file from those editions until their persistence behavior is changed separately. This finding is Static only; no Python code was run and no config was rewritten.

## Sources checked

- [xrdp upstream quick start and platform notes](https://github.com/neutrinolabs/xrdp) — package names, default port, and distribution notes.
- [xrdp upstream systemd unit template](https://github.com/neutrinolabs/xrdp/blob/devel/instfiles/xrdp.service.in) — unit dependency on `xrdp-sesman.service`.
- [Ubuntu Noble xrdp package file list](https://packages.ubuntu.com/noble/amd64/xrdp/filelist) — packaged unit files and configuration path.
- [Ubuntu package search for xrdp](https://packages.ubuntu.com/search?arch=any&keywords=xrdp&searchon=sourcenames&section=all&suite=all) — supported Ubuntu releases/package availability.
- [Ubuntu package search for TigerVNC standalone server](https://packages.ubuntu.com/search?keywords=tigervnc-standalone-server) — package availability.
- [Debian TigerVNC server manual](https://manpages.debian.org/unstable/tigervnc-standalone-server/vncserver.1.en.html) — `-rfbport`, `-localhost`, and display-to-port behavior.
- [TigerVNC upstream Xvnc manual](https://github.com/TigerVNC/tigervnc/blob/master/unix/xserver/hw/vnc/Xvnc.man) — port, security-type, and clipboard options.
- [TigerVNC upstream per-user systemd template](https://github.com/TigerVNC/tigervnc/blob/master/unix/vncserver/vncserver%40.service.in) — user mapping/configuration is required; do not assume a single unit instance.
- [Debian APT lock implementation](https://github.com/Debian/apt/blob/main/apt-pkg/deb/debsystem.cc) — confirms `DPkg::Lock::Timeout` is read by APT's dpkg lock path; current automation sets it to 60 seconds.
- [Fedora xrdp package](https://packages.fedoraproject.org/pkgs/xrdp/xrdp/) and [Fedora TigerVNC server package](https://packages.fedoraproject.org/pkgs/tigervnc/tigervnc-server/) — package availability only, not proof of install/start behavior on a target host.

## Validation record

- **Executed.** The designated Linux compile host synced `88063e1` and passed `cargo check --locked --all-targets` for both Rust client crates without warnings. This compiled test targets but did not execute assertions.
- **Executed.** The designated Linux compile host synced product code through `385aec4`, then docs-only commit `916d24c`, and passed `cargo check --locked --all-targets` for both Rust client crates without warnings. This compiled test targets but did not execute assertions.
- **Executed.** Workflow `46269954365` passed Linux and Windows-target checks for both Rust client crates at `385aec4`.
- **Executed.** The Windows client's inventory script reported Alpine/APK/OpenRC correctly for an absent and a registered-stopped dummy xrdp service in an auto-removed Alpine 3.23 container. The dummy service was not started.
- **Executed.** Shell fixtures checked installed versus residual APT records, RPM missing-package errors, Pacman/APK version parsing, and xrdp audio package candidates. The encoded Windows inventory command was below the cmd.exe command limit.
- **Static only.** Rust test targets compile. Fixtures cover malformed and truncated inventory, approved action command validation, missing-service install routing, package removal plans, partial completion, cancellation, and output redaction. Compile checking does not execute their assertions.
- **Not executed.** Live Windows PowerShell inventory, package transactions and service actions in disposable targets, RDP audible playback, and the UI theme/DPI matrix. Windows-client distro-specific manual hints and audio-module plans are compile-checked only; their commands were not executed on target systems.

### Clean-image Linux inventory

**Executed** at product revision `674a1ca`. Passed the checked-in inventory
script directly to `sh -s` in disposable Podman images. The script exited
successfully and emitted complete `SLD/1` records with the expected OS ID,
package manager and no installed RDP or VNC server.

| Image | OS ID | Package manager |
|---|---|---|
| Ubuntu 24.04 | ubuntu | apt |
| Debian 13 | debian | apt |
| Fedora 44 | fedora | dnf |
| Rocky Linux 9.9 | rocky | dnf |
| openSUSE Leap 16.0 | opensuse-leap | zypper |
| Arch rolling image | arch | pacman |
| Alpine 3.23.8 | alpine | apk |

These runs exercised the shell inventory and record framing. The SSH transport,
Rust parser, live init behavior, package actions, and desktop sessions require
separate validation.

**Executed** on a separate Alpine container with both packages installed and
no desktop sessions started. Inventory reported xrdp installed at
`0.10.6-r0`, TigerVNC installed at `1.15.0-r2`, and no manual VNC process.
Alpine's xrdp package post-install emitted an `openssl: not found` warning
in the minimal image. This fixture establishes package recognition. It
does not establish that an xrdp login would succeed.

**Executed** at product revision `d85115d`. A running TigerVNC 1.15.0
session in disposable Alpine reported display `:7`, port `5997`, a manual
process, and IPv4 and IPv6 loopback listeners. The pre-fix inventory missed the
display because BusyBox ps lacks the options the script used. A separate Alpine
fixture used a plain TCP listener and an xrdp configuration with port `3397`.
Inventory correctly attributed that port to the RDP profile. These fixtures
exercise inventory. They do not exercise the SSH transport or an RDP login.

**Executed** in a disposable Debian 13 container. With two fixture packages
installed, direct removal of the required package failed with a dependency
error and both packages remained installed.

**Executed** against disposable Alpine OpenSSH. A pinned host key and a
key-authenticated account with UID 1000 and no sudo ran the Linux OS probe and
the quoted inventory command. The result reported Alpine/APK, the unprivileged
account, both packages absent, and complete record framing. The fixture
exercised the SSH command shape and shell script directly. The Rust caller
still needs an end-to-end runtime check.
