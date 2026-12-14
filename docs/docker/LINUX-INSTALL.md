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
