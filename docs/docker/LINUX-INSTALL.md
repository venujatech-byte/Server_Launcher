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
