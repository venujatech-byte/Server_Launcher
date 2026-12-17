# Linux Docker installer audit

2026-12-14. Review scope: package and standalone command generation only.
No package transactions, Engine startup, GUI, or SSH sessions were run.
The following are targets for verification, not claims of native runtime success.

- F-540: APT tested for the Engine when requesting a CLI; did not check release, package architecture or an existing key.
- F-541: RPM paths had no version/architecture checks or compatible CLI-to-Engine plan.
- F-542: pacman was invisible; APK plans assumed all releases had the same community packages.
- F-543: standalone trusted the archive's adjacent checksum and searched the full extracted tree.

## F-540: APT

[Ubuntu](https://docs.docker.com/engine/install/ubuntu/) 22.04, 24.04, 26.04, 26.10;
[Debian](https://docs.docker.com/engine/install/debian/) 12 and 13.
Use the [Docker architecture matrix](https://docs.docker.com/engine/install/)
and verify the package ABI with dpkg, including armhf userspace on an arm64 kernel.
[Raspberry Pi OS](https://docs.docker.com/engine/install/raspberry-pi-os/) uses
Debian armhf for ARMv7 or arm64 for 64-bit; not ARMv6. Both newly acquired and
pre-existing docker.asc must match the reviewed official Debian/Ubuntu key.
The index check now looks for Docker's CLI in the selected suite and architecture.
Keep APT's --no-remove guard. Resolve conflicting packages manually.

## F-541: DNF

Use Docker CE for both modes, not a mix of the Fedora moby-engine CLI and
upstream docker-ce-cli. Reviewed the official repo files and matching RPM key
on [Fedora](https://docs.docker.com/engine/install/fedora/) 44/45
([43 reached end of life](https://discussion.fedoraproject.org/t/fedora-linux-43-has-reached-end-of-life/210034)),
[CentOS Stream](https://docs.docker.com/engine/install/centos/) 9/10,
[RHEL](https://docs.docker.com/engine/install/rhel/),
[Rocky](https://docs.docker.com/engine/install/rockylinux/),
[AlmaLinux](https://docs.docker.com/engine/install/almalinux/) and
[Oracle Linux](https://docs.docker.com/engine/install/oraclelinux/) 8/9/10.
Target x86_64/aarch64, plus ppc64le on Fedora and Stream, s390x on RHEL.
Do not replace existing divergent repo files, remove conflicting packages,
or change subscriptions or host repositories to satisfy dependencies.
CentOS needs extras. DNF must resolve the selected packages itself.

## F-542: Arch Linux and Alpine

[Arch Linux docker](https://archlinux.org/packages/extra/x86_64/docker/files/)
bundles CLI, daemon and service. Use it only for x86_64 Engine with
[Compose](https://archlinux.org/packages/extra/x86_64/docker-compose/files/) and
[Buildx](https://archlinux.org/packages/extra/x86_64/docker-buildx/files/).
CLI-only uses the standalone route instead. Use the host's already up-to-date
[pacman](https://man.archlinux.org/man/pacman.8.en) database. If stale,
update the host separately; do not trigger a partial or full system upgrade.

[Alpine community](https://alpinelinux.org/releases/) 3.25 requires configured
community repositories. Confirmed docker, docker-openrc, docker-cli,
docker-cli-compose and docker-cli-buildx entries in the official
[3.25 indexes](https://dl-cdn.alpinelinux.org/alpine/v3.25/community/) for
x86_64, aarch64, x86, armv7, armhf, riscv64, ppc64le, s390x and loongarch64.
APK resolves the package ABI. Only Engine mode requires OpenRC.
Review the release gate when Alpine community support rolls forward.

## F-543: standalone CLI

For other Linux hosts, the CLI-only fallback requires /usr/local/bin in the
user's PATH and the archive tools. Both Docker 29.10.2 CLI archives matched
their published SHA-256 values and contained the bin/docker regular file:
[x86_64](https://download.docker.com/linux/static/stable/x86_64/)
and [aarch64](https://download.docker.com/linux/static/stable/aarch64/).
Archive data was inspected, not executed. Extract only that member after
matching the pinned digest. No plugin, daemon or PATH changes. A version bump
must recheck both digests and member paths. Other Engine targets stay manual.

## F-544: retained Engine configuration

Before a fresh Engine install only, stop for review if the scan sees
[daemon.json](https://docs.docker.com/engine/daemon/), the
[systemd service drop-in directory](https://docs.docker.com/engine/daemon/proxy/)
or [Alpine OpenRC's Docker settings](https://github.com/alpinelinux/aports/blob/3.25-stable/community/docker/docker.confd)
for the detected init system. Check existence and dangling symlinks only.
Do not read, change or delete settings. An installed service retains its
start-only path and this check does not block CLI-only setup.
