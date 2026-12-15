# Docker installer audit

This report covers the installer in `shared/docker/page/install/backend/` in both desktop editions. No UI files, labels, or layouts are part of this work. **CLI-only installs the command line; it does not start a daemon.** A package manager can also resolve prerequisites or recommended plugins; the Debian simulation included Compose and Buildx as recommendations, not a daemon. A full Linux plan verifies the selected machine's Linux daemon socket and its plugins. Windows Docker Desktop needs a supported local Windows client and a working WSL 2 setup.

## Platform coverage and native verification

| Target | Installer route reviewed | Native install in this audit |
| --- | --- | --- |
| Ubuntu and Debian | Supported release/codename, signed APT repo, CLI and Engine routes separate | Not run |
| Raspberry Pi OS | Device architecture and official current package availability govern the Engine route | Not run |
| Fedora | Native CLI and supported Docker RPM Engine route | Not run |
| RHEL, CentOS Stream, Rocky, AlmaLinux, Oracle Linux | Supported release and architecture, vendor repository and signing key, package conflicts | Not run |
| Alpine Linux | Native community CLI package; Engine and OpenRC service where available | Not run |
| Arch Linux | Native package/manager and service gating; no automatic system-wide upgrade | Not run |
| Other Linux targets | Pinned standalone CLI only when arch/tools match; otherwise manual. An unverified distribution isn't offered automatic Engine setup. | Not run |
| Windows x64 and ARM64 clients | WinGet portable CLI where available; Desktop requires the supported client build, vendor servicing, WSL 2, and hardware prerequisites | Not run |
| Windows Server, including SSH targets | No Docker Desktop. CLI-only requires a supported WinGet environment. Use an authorized Linux VM or SSH Linux engine for the app's Linux-container workflow. | Not run |
| macOS and other kernels | Not auto-installed by this app; do not treat the Linux binary or Windows Desktop plan as a substitute | Outside current automatic installer |

A supported release may have separate architecture, edition, package-channel, virtualization or servicing conditions. This table is not a claim that every point release, derivative distribution, VPN/SSH environment, or Windows edition was exercised.

## Evidence and limits

- PowerShell `Parser.ParseFile` checks the actual embedded recipe syntax without invoking the installer, WSL, WinGet, or any elevated process. PowerShell 7 coverage is not a native Windows PowerShell 5.1 or UAC check.
- POSIX and BusyBox shell parsers check source without running package managers. Linux scan fixtures substitute synthetic OS release, package manager and init/service evidence; they do not install an engine or run a daemon.
- Targeted Cargo all-target checks compile the recipe fixtures but do not run them. A real package transaction, rootless setup, Desktop sign-in, agreement, restart, and host-key trust remain native verification items.
- The standalone CLI is not an automatic update service and does not install Compose/Buildx. Project automation should not grant access to the Docker socket or remove existing Docker/container packages just to get to a nominally successful result.

### Disposable native acceptance

Before calling any route production-verified, repeat it in a fresh disposable VM for each advertised release and architecture, then cover these cases:

1. CLI-only resolves `docker --version` under the same user/environment that launched the app. It must not imply that the daemon or plugins were installed or started.
2. For a full Linux install, confirm packages come from the reviewed signed source and the existing Docker state is preserved. Verify the service, the intended Unix socket, Linux engine type, Compose and Buildx. If the ordinary account cannot access the socket, report that rather than changing group memberships.
3. Check the already-running, stopped, rootless, manually installed, masked, and ambiguous cases. Only the planned operation may proceed, on the reviewed host.
4. On Windows, test supported x64/ARM64 clients, older builds, Server rejection for Desktop, existing/local WinGet, no Winget, WSL absent/too old, reboot pending, and redirected environments. Review the vendor agreement in the Desktop window if required. Distinguish the Linux engine from CLI availability.
5. For SSH, use a verified disposable host key and exercise passwordless and password-required sudo, doas, denial, cancel, and reconnect. Verify failure surfaces accurately and no unexpected package or service command crosses targets. Use only sanitized evidence.

## Upstream references

- [Docker Engine platform install guide](https://docs.docker.com/engine/install/) and [standalone binary caveats](https://docs.docker.com/engine/install/binaries/)
- [Docker Desktop on Windows](https://docs.docker.com/desktop/setup/install/windows-install/) and [WSL setup](https://learn.microsoft.com/en-us/windows/wsl/install)
- [Microsoft WinGet support and setup](https://learn.microsoft.com/en-us/windows/package-manager/winget/)
- [Microsoft's Docker CLI 29.10.2 package manifest](https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests/d/Docker/DockerCLI/29.10.2/Docker.DockerCLI.installer.yaml)
- [Arch Linux Docker packages](https://archlinux.org/packages/extra/x86_64/docker/) and [Alpine packages](https://pkgs.alpinelinux.org/packages?name=docker)
- [Microsoft PowerShell parser reference](https://learn.microsoft.com/en-us/dotnet/api/System.Management.Automation.Language.Parser)

### Observed installer evidence (2026-12-14)

- Read signed Docker repository metadata for **Debian 13 amd64** and ran APT's `--simulate --no-remove` for CLI-only and for the full five-package Engine plan. Both resolved, including Engine/CLI 29.10.2, and neither proposed package removals. No package was installed.
- Independently confirmed the two official 29.10.2 standalone CLI archive endpoints and SHA-256 values; both downloaded archives matched the pins and contained the intended `bin/docker` member. No downloaded Docker executable was run.
- Replayed 19 Linux scanner cases under both Dash and BusyBox ash using stubs. Coverage includes native managers, clean and existing services, masked, orphaned, per-user and retained-config states, and unsupported init. The two shells produced identical facts; no service was queried or modified.
- The password-sudo route prevents an unused credential line reaching the package step and follows the [upstream sudo reply size](https://raw.githubusercontent.com/sudo-project/sudo/main/include/sudo_plugin.h). This does not promise immediate cancellation or removal of all remote descendants after a disconnect.
- Verified the normal Arch conflict-removal default from the [pacman source](https://gitlab.archlinux.org/pacman/pacman/-/blob/54d9411/src/pacman/callback.c#L462-492); the reviewed recipe never requests a full upgrade or database-only refresh. This remains a source check, not a package transaction.

Before releasing this patch, replay the whole commit series on the verified backend checkpoint and run Linux and Windows GNU Cargo check, workspace check, Clippy, POSIX/BusyBox syntax, PowerShell parser checks, and the no-UI diff guard. Treat all install/start/cancellation UX on native hosts as still unverified.

### Release-specific architecture checks (2026-12-15)

Fresh CLI and Engine plans now reject these release and architecture combinations
before offering automated steps. Docker's stable APT index for [Ubuntu 26.10](https://download.docker.com/linux/ubuntu/dists/stonking/stable/)
lists AMD64, ARM64 and ARMHF; [Ubuntu 26.04](https://download.docker.com/linux/ubuntu/dists/resolute/stable/)
also lists Power and IBM Z. The [Fedora 45 RPM index](https://download.docker.com/linux/fedora/45/)
lists ARM64 and x86-64, while [Fedora 44](https://download.docker.com/linux/fedora/44/)
still publishes Power packages. Inert plan tests cover the exact release/architecture
pairs for both modes. These are repository availability checks, not native installs.
