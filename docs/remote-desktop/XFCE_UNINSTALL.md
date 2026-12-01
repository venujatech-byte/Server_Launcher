# Server Launcher — XFCE desktop uninstallation

**Scope:** XFCE only • package detection, manual removal commands, SSH automation, and verification.  
**Revision:** 2026-12-01 • experimental implementation reference, not a tested support certification.

## 1. Supported OS matrix

| OS | Target releases (as supplied) | Native package manager | Proposed automatic method |
|---|---|---|---|
| Ubuntu | 22.04, 24.04, 26.04 LTS | APT | APT preview + guarded removal |
| Debian | 12, 13 | APT | Same as Ubuntu |
| Kali Linux | Rolling | APT | Same as Ubuntu; Kali metapackage included |
| AlmaLinux | 8, 9 | DNF / RPM | Exact RPM erase with dependency check |
| Rocky Linux | 8, 9 | DNF / RPM | Same as AlmaLinux |
| Oracle Linux | 8, 9 | DNF / RPM | Same as AlmaLinux |
| CentOS Stream | 9 | DNF / RPM | Same as AlmaLinux |
| Fedora | 44, 45 | DNF / RPM | Same as AlmaLinux |
| openSUSE Leap | 16.0, 16.1 | Zypper / RPM | Exact RPM erase with dependency check |
| openSUSE Tumbleweed | Rolling | Zypper / RPM | Same as Leap |
| Arch Linux | Rolling | Pacman | Exact package removal, dependency checks enabled |
| Alpine Linux | 3.24 | APK | Preview and explicit transaction review |
| Amazon Linux | 2023 | DNF / RPM | Detect installed RPMs; source builds manual |
| Gentoo | Rolling | Portage | Staged manual review + targeted depclean |
| Windows Server | 2019, 2022, 2025 | Not applicable natively | WSL / Linux guest only |
| Windows 11 Pro | Listed Windows 11 Pro builds | Not applicable natively | WSL / Linux guest only |

The release labels are the requested targets, not claims that all releases or XFCE packages were verified on a live system. Repository content and package names vary. No repository installation or package update is required merely to uninstall local packages.

## 2. Uninstall policy

- Keep SSH, XRDP, xorgxrdp, TigerVNC, Xorg, display managers, other desktop environments, firewall rules, user data, and VNC passwords. XFCE removal may nevertheless make existing XFCE-configured RDP/VNC sessions unusable until a replacement session is selected.
- Remove the installed XFCE metapackages and core desktop/session packages; optionally remove XFCE add-ons where explicitly selected. The automatic script includes `xfce4-*` package names, including XFCE terminal and plugins; it does not automatically remove shared libraries (`libxfce4*`, `libxfce4ui`, `libxfce4util`), Thunar, xfconf, exo, garcon, tumbler, or unrelated applications. Some remaining XFCE-related packages are intentional.
- Do not run unrestricted `autoremove`, DNF group removal, Zypper `--clean-deps`, `pacman -Rns/-Rc/-Rdd`, or global Portage depclean. Never bypass dependency checks.
- Do not stop SSH or reboot. Do not switch the default boot target or disable LightDM automatically.
- Use an independent SSH session. Log out of XFCE locally and remotely before removal. On a Kali or Xubuntu system where XFCE is the primary desktop, make sure the user accepts losing the graphical desktop or has configured a replacement.
- Preview and obtain approval before applying. Package dependency rules and maintainer scripts vary; no package-removal script can guarantee zero side effects. Keep package operations serialized and review a fresh transaction if the package database changes.
- Package removal does not delete per-user configuration. Optional settings reset is a different user-approved operation.

Server Launcher can remove confirmed XFCE metapackages and core packages on supported hosts regardless of how they were installed. The review lists the exact targets and requires an explicit acknowledgement before removal.

## 3. Manual commands by distribution

The lists below are common examples, not exhaustive. Select only installed packages. Preview first; remove the `--dry-run`, `-s`, `--assumeno`, or `--print` flag only after reviewing. Do not accept a transaction that removes protected software or anything outside the approved XFCE set. The automatic script in section 4 discovers installed package names instead of relying on these examples.

### Ubuntu 22.04 / 24.04 / 26.04, Debian 12 / 13, Kali Rolling

```sh
# Inspect installed packages and architecture suffixes.
dpkg-query -W -f='${db:Status-Status}\t${binary:Package}\n' | grep -E 'xfce|xfdesktop|xfwm4|xubuntu'
# Example core desktop transaction (omit packages not installed).
sudo apt-get -s -o APT::Get::AutomaticRemove=false remove xfce4 xfce4-session xfce4-panel xfce4-settings xfdesktop4 xfwm4
sudo apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove xfce4 xfce4-session xfce4-panel xfce4-settings xfdesktop4 xfwm4
```

Include installed metapackages where relevant: `xfce4-goodies`, `task-xfce-desktop` (Debian), `kali-desktop-xfce` (Kali), `xubuntu-desktop`, `xubuntu-desktop-minimal`, `xubuntu-core` (Ubuntu flavors). If additional packages are proposed, inspect the dependencies rather than forcing removal. For example, a higher-level Kali metapackage might depend on the XFCE metapackage; the guarded script refuses unrelated removals. `remove` preserves Debian conffiles where applicable. `purge` is a separate optional package-configuration reset, not a way to delete home-directory settings.

### AlmaLinux 8/9, Rocky Linux 8/9, Oracle Linux 8/9, CentOS Stream 9, Fedora 44/45, Amazon Linux 2023

```sh
rpm -qa --qf '%{NAME}\n' | grep -E '^(xfce4|xfdesktop|xfwm4)'
# Native package manager, with unused dependency cleanup disabled.
sudo dnf --assumeno --setopt=clean_requirements_on_remove=False remove xfce4-session xfce4-panel xfce4-settings xfdesktop xfwm4
sudo dnf --setopt=clean_requirements_on_remove=False remove xfce4-session xfce4-panel xfce4-settings xfdesktop xfwm4
```

DNF preview may return a nonzero status because the transaction was declined. DNF can still remove reverse dependencies even with dependency cleanup disabled. The strict automatic backend below uses `rpm -e --test` and `rpm -e` with exact installed names instead: dependency conflicts cause refusal rather than expanding the removal set. Direct RPM transactions do not create native DNF transaction history and can leave package-group/reason metadata stale. Use native DNF interactively if maintaining DNF history/group tracking is necessary. On Amazon Linux 2023, AWS documents GNOME as its graphical desktop and SPAL provides some XFCE packages; detect actual installed RPMs, never assume XFCE is present or enable external repositories just to remove it.

### openSUSE Leap 16.0 / 16.1 and Tumbleweed

```sh
rpm -qa --qf '%{NAME}\n' | grep -Ei 'xfce|xfdesktop|xfwm4'
sudo zypper remove --dry-run xfce4-session xfce4-panel xfce4-settings xfdesktop xfwm4
sudo zypper remove xfce4-session xfce4-panel xfce4-settings xfdesktop xfwm4
```

Inspect installed XFCE pattern packages too (e.g. `patterns-xfce-xfce` and `patterns-xfce-xfce_basis`). Include installed XFCE-specific pattern RPMs in the same transaction if needed. Do not remove the `x11` pattern or other broad patterns. On transactional/read-only variants, use the distribution's transactional update workflow manually; the guide does not support them automatically. The exact RPM script does not update Zypper history like a native Zypper transaction.

### Arch Linux Rolling

```sh
pacman -Qq | grep -E '^(xfce4|xfdesktop|xfwm4)'
sudo pacman -R --print --print-format '%n' xfce4-session xfce4-panel xfce4-settings xfdesktop xfwm4
sudo pacman -R xfce4-session xfce4-panel xfce4-settings xfdesktop xfwm4
```

`xfce4` is normally a package group on Arch, not a single metapackage. The script uses installed package names, including packages from AUR if they match the selected names. Do not force-remove a package if another installed package requires it. Pacman preserves applicable configuration backups on plain `-R`.

### Alpine Linux 3.24

```sh
apk info | grep -E '^(xfce4|xfdesktop|xfwm4)'
cat /etc/apk/world
# If xfce4 is explicitly installed in world:
sudo apk del --simulate xfce4
sudo apk del xfce4
```

Run as root if sudo is unavailable (`doas` may be configured instead). APK modifies the world set and may remove dependencies that are no longer required. Inspect the entire simulated transaction. If it proposes removing protected or unrelated software, do not apply; retain required packages explicitly only with user approval, and preview again. If XFCE is pulled in by a world entry with a different name or virtual package, inspect that entry and handle it manually. Do not remove OpenRC or alter its default runlevel. Installations created with `setup-desktop` can have additional components not selected here. The script requires the separately approved `--apply-reviewed` mode for APK.

### Gentoo Rolling

```sh
# Identify installed XFCE core packages.
ls -d /var/db/pkg/xfce-base/* 2>/dev/null
# Review current world entries before making changes.
grep -E '^xfce-base/' /var/lib/portage/world
```

Use the staged Gentoo script in section 5. Portage `--unmerge` bypasses normal reverse dependency safety, so this guide uses targeted `--depclean`, not `--unmerge`. If a desktop profile, set, or another package still requires XFCE, stop and resolve it manually. No global depclean is needed.

### Windows Server 2019 / 2022 / 2025 and Windows 11 Pro

XFCE is not a native Windows desktop environment. Do not remove Windows RDP, Explorer, Windows features, or WSL itself.

```powershell
wsl.exe --list --verbose
# Example: replace Ubuntu with the actual distribution name.
wsl.exe --distribution Ubuntu -- cat /etc/os-release
```

If XFCE runs inside WSL, open that distribution and use its corresponding Linux instructions. If XFCE runs inside a VM, connect to the guest OS instead. Never use `wsl --unregister` to remove XFCE; it deletes the entire distribution and all its data. Nonstandard Windows ports require their own vendor procedure.

## 4. Shared automatic uninstallation script (POSIX sh)

Save the block below as `xfce-uninstall.sh`. The same script detects the OS and chooses its package backend. Run it as root with a trusted shell. It does not read a password, use `eval`, or delete user configuration. It defaults to preview. On RPM systems, use it only on ordinary writable package-managed installations; it is not intended for rpm-ostree/transactional variants. Package-name matching is deliberately conservative; review it for custom repositories. Verify actual package identity before use on untrusted third-party packages.

```sh
#!/bin/sh
# Server Launcher: conservative package-managed XFCE removal.
set -eu
export LC_ALL=C
mode=${1:---preview}
case "$mode" in --preview|--apply|--apply-reviewed) ;; *) echo 'Usage: xfce-uninstall.sh [--preview|--apply|--apply-reviewed]' >&2; exit 2;; esac
[ "$(id -u)" = 0 ] || { echo 'Run as root using sudo or doas.' >&2; exit 2; }
[ -r /etc/os-release ] || { echo 'Cannot detect OS.' >&2; exit 2; }
. /etc/os-release
case "${ID-}" in
 ubuntu|debian|kali) backend=apt;;
 almalinux|rocky|ol|centos|fedora|amzn|opensuse-leap|opensuse-tumbleweed) backend=rpm;;
 arch) backend=pacman;;
 alpine) backend=apk;;
 gentoo) backend=portage;;
 *) echo "Unsupported OS: ${ID-unknown}" >&2; exit 2;;
esac
printf 'OS: %s %s; backend: %s; mode: %s\n' "$ID" "${VERSION_ID-rolling}" "$backend" "$mode"
# Match package names, not arbitrary package descriptions or filesystem paths.
is_xfce() {
 case "$1" in
  xfce4|xfce4-*|xfdesktop|xfdesktop4|xfdesktop4-data|xfwm4|xfwm4-*|xfce4-about|xfce4-meta|task-xfce-desktop|kali-desktop-xfce|xubuntu-desktop|xubuntu-desktop-minimal|xubuntu-core|patterns-xfce-xfce|patterns-xfce-xfce_basis|patterns-openSUSE-xfce|patterns-openSUSE-xfce_basis) return 0;;
  *) return 1;;
 esac
}
# An active XFCE session must be closed by its owner before uninstalling.
if ! command -v pgrep >/dev/null 2>&1; then
 echo 'pgrep is unavailable; verify sessions manually before applying.' >&2
 [ "$mode" = --preview ] || exit 3
elif pgrep -x xfce4-session >/dev/null 2>&1; then
 echo 'Active XFCE session detected. Log out before applying.' >&2
 [ "$mode" = --preview ] || exit 3
fi
# Use a private temporary directory; no user files are touched.
umask 077
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' HUP TERM
case "$backend" in
 apt)
  dpkg-query -W -f='${db:Status-Status}\t${binary:Package}\n' > "$work/raw"
  awk '$1=="installed" {print $2}' "$work/raw" > "$work/installed";;
 rpm) rpm -qa --qf '%{NAME}\n' > "$work/installed";;
 pacman) pacman -Qq > "$work/installed";;
 apk) apk info > "$work/installed";;
 portage)
  # Portage atoms are handled separately; restrict to explicitly named core packages.
  for n in xfce4-meta xfce4-session xfce4-panel xfce4-settings xfce4-appfinder xfdesktop xfwm4; do
   if portageq has_version / "xfce-base/$n"; then printf '%s\n' "xfce-base/$n"; fi
  done > "$work/installed";;
esac
if [ "$backend" = portage ]; then
 sort -u "$work/installed" > "$work/targets"
else
 while IFS= read -r p; do
  # Strip Debian architecture suffix for matching, retain it for actual removal.
  case "$p" in ''|*[!A-Za-z0-9.+:_-]*|-*) continue;; esac
  if is_xfce "${p%%:*}"; then printf '%s\n' "$p"; fi
 done < "$work/installed" > "$work/unsorted"
 sort -u "$work/unsorted" > "$work/targets"
fi
if [ ! -s "$work/targets" ]; then
 echo 'No matching installed XFCE packages. Check for custom/source installations.'
 exit 0
fi
printf 'Selected packages:\n'; cat "$work/targets"
set --
while IFS= read -r p; do set -- "$@" "$p"; done < "$work/targets"
case "$backend" in
 apt)
  apt-get -s -o APT::Get::AutomaticRemove=false remove -- "$@" > "$work/plan"
  cat "$work/plan"
  # Fail closed if APT proposes installing/configuring anything or removing outside selection.
  if grep -Eq '^(Inst|Conf) ' "$work/plan"; then echo 'Unexpected install/configure action; manual review required.' >&2; exit 4; fi
  awk '/^(Remv|Purg) / {print $2}' "$work/plan" > "$work/removals"
  [ -s "$work/removals" ] || { echo 'No parseable removal plan; manual review required.' >&2; exit 4; }
  while IFS= read -r p; do
   if ! grep -Fxq -- "$p" "$work/targets"; then
    echo "Additional package or architecture mismatch in plan: $p; refusing." >&2; exit 4
   fi
  done < "$work/removals"
  while IFS= read -r p; do
   grep -Fxq -- "$p" "$work/removals" || { echo "Selected package not in removal plan: $p" >&2; exit 4; }
  done < "$work/targets"
  [ "$mode" = --preview ] || env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false remove -y -- "$@";;
 rpm)
  # Exact names only, normal RPM dependency checking; no automatic dependency removal.
  rpm -e --test --allmatches -- "$@"
  [ "$mode" = --preview ] || rpm -e --allmatches -- "$@";;
 pacman)
  pacman -R --print --print-format '%n' -- "$@"
  [ "$mode" = --preview ] || pacman -R --noconfirm -- "$@";;
 apk)
  # apk del modifies world and can also purge orphaned dependencies.
  apk del --simulate "$@"
  case "$mode" in
   --preview) ;;
   --apply) echo 'Review the APK plan, then use --apply-reviewed.' >&2; exit 4;;
   --apply-reviewed) apk del "$@";;
  esac;;
 portage)
  # Deselect only explicitly requested XFCE atoms. Do not run global depclean.
  if [ "$mode" = --preview ]; then
   echo 'Current dependency preview (world selections still intact):'
   emerge --pretend --verbose --depclean "$@"
   echo 'For Gentoo follow the staged review procedure in the guide.'
  else
   echo 'Gentoo requires a staged deselect + targeted depclean review; see guide.' >&2; exit 4
  fi;;
esac
if [ "$mode" = --preview ]; then echo 'Preview complete; no packages removed.'; exit 0; fi
# A retained executable is a partial result, not success.
for bin in startxfce4 xfce4-session xfce4-panel xfdesktop xfwm4; do
 if command -v "$bin" >/dev/null 2>&1; then
  echo "XFCE component remains: $(command -v "$bin"); rescan or manual review required." >&2; exit 5
 fi
done
echo 'Core XFCE executables not found in PATH. Rescan package database and sessions.'
```

### Execution commands

```sh
# All supported Linux package backends: preview only.
sudo -n -- sh ./xfce-uninstall.sh --preview

# APT, ordinary RPM systems and Arch: after user approves the preview.
sudo -n -- sh ./xfce-uninstall.sh --apply

# Alpine: only after explicit review of the entire APK transaction.
sudo -n -- sh ./xfce-uninstall.sh --apply-reviewed
```

When root is the SSH user, omit sudo. On systems with doas, use the locally configured doas authorization. If password-based sudo is required, use a distinct authenticated SSH command and send the sudo password through stdin with `sudo -k -S -p '' -- sh /trusted/path/xfce-uninstall.sh --apply`; never put the password in argv, environment variables or logs. Do not send the script body through the same stdin channel used for sudo authentication. Use a trusted, preferably root-owned, script path rather than an arbitrary writable remote file. Close stdin after authentication, if no more input is required. Do not elevate user-controlled files without validating their integrity.

`--apply` reruns the preflight; it is not a substitute for prior approval. APT plan parsing is intentionally strict and may reject valid architecture-qualified transactions. The preview is not an atomic guarantee against concurrent package changes. The application should serialize package operations, avoid concurrent system updates, and rescan after failures. APK's reviewed mode does not automatically compare the transaction to the previously approved one: the application must review the fresh plan and prevent intervening changes. Do not offer unattended APK removal when those conditions are not met.

## 5. Gentoo staged removal script

This is a separate procedure because deselection changes the world file even before uninstallation. Save as `xfce-gentoo-uninstall.sh`. Execute `--deselect` only after approval of the installed atoms, then `--preview` and review the resulting targeted depclean plan. Finally execute `--apply-reviewed` only after approval. The script does not automatically roll back world selections. If removal is cancelled after deselect, restore only the original XFCE entries with the administrator's approval (e.g. using `emerge --noreplace` for originally selected atoms); do not overwrite unrelated concurrent world changes. Do not run on a system whose selected profile mandates XFCE.

```sh
#!/bin/sh
set -eu
export LC_ALL=C
[ "$(id -u)" = 0 ] || exit 2
. /etc/os-release
[ "$ID" = gentoo ] || exit 2
mode=${1:---preview}
case "$mode" in --list|--deselect|--preview|--apply-reviewed) ;; *) exit 2;; esac
if [ "$mode" = --deselect ] || [ "$mode" = --apply-reviewed ]; then
 command -v pgrep >/dev/null 2>&1 || exit 3
 if pgrep -x xfce4-session >/dev/null 2>&1; then
  echo 'Close XFCE sessions first.' >&2; exit 3
 fi
fi
set --
for name in xfce4-meta xfce4-session xfce4-panel xfce4-settings xfce4-appfinder xfdesktop xfwm4; do
 atom=xfce-base/$name
 if portageq has_version / "$atom"; then set -- "$@" "$atom"; fi
done
[ "$#" -gt 0 ] || { echo 'No matching XFCE core packages.'; exit 0; }
printf 'Selected atoms:\n'; printf '%s\n' "$@"
case "$mode" in
 --list) grep -E '^xfce-base/' /var/lib/portage/world || : ;;
 --deselect) emerge --ask=n --deselect "$@" ;;
 --preview) emerge --pretend --verbose --depclean "$@" ;;
 --apply-reviewed)
  emerge --pretend --verbose --depclean "$@"
  emerge --ask=n --depclean "$@"
  if command -v startxfce4 >/dev/null 2>&1 || command -v xfce4-session >/dev/null 2>&1; then
   echo 'XFCE session remains; manual dependency review required.' >&2; exit 5
  fi
  ;;
esac
```

```sh
sudo -n -- sh ./xfce-gentoo-uninstall.sh --list
# Approval of deselection is separate from removal approval.
sudo -n -- sh ./xfce-gentoo-uninstall.sh --deselect
sudo -n -- sh ./xfce-gentoo-uninstall.sh --preview
# Apply only after the administrator approves the full targeted depclean plan.
sudo -n -- sh ./xfce-gentoo-uninstall.sh --apply-reviewed
```

This intentionally covers core packages, not every `xfce-extra` plugin. Installed plugins can block core removal; inspect and deselect/depclean approved plugin atoms separately or in the same reviewed targeted transaction. Do not blindly delete `/var/db/pkg` or use `emerge --unmerge` to overcome a dependency refusal.

## 6. Optional XFCE settings reset (current user only)

This is **not** part of normal package uninstallation. Execute as the intended normal SSH user, without sudo, only if they want to reset XFCE settings and after closing XFCE. Back up any desired configuration first. Check custom `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` before proceeding; the example only handles default paths. It intentionally avoids clearing the entire `~/.cache/sessions` directory because that can include other desktop session data.

```sh
# Confirm these paths belong to the intended user before removal.
printf '%s\n' "$HOME/.config/xfce4"
ls -ld -- "$HOME/.config" "$HOME/.config/xfce4" 2>/dev/null
# Optional manual deletion after confirming the path and ownership:
rm -rf -- "$HOME/.config/xfce4"
```

Never use this deletion automatically against arbitrary home directories or symlinked parents. Preserve `~/.vnc`, `~/.config/tigervnc`, `~/.xsession`, `~/.xinitrc`, and other user startup files unless separately verified as app-owned and approved. If an app-owned startup file still references `startxfce4`, show that XFCE is unavailable and let the user choose a different session or restore the previous backed-up file. Do not change the default desktop automatically.

## 7. Verification after removal

```sh
for name in startxfce4 xfce4-session xfce4-panel xfdesktop xfwm4; do
 if command -v "$name" >/dev/null 2>&1; then
  printf 'Remaining: %s\n' "$(command -v "$name")"
 fi
done
pgrep -a -x xfce4-session || :
# Session definitions may still reference an uninstalled or custom desktop:
ls -l /usr/share/xsessions/*xfce* /usr/share/wayland-sessions/*xfce* 2>/dev/null || :
```

Repeat the package inventory for the OS. On systemd hosts, inspect SSH and remote desktop services without changing them:

```sh
systemctl is-active ssh.service sshd.service xrdp.service 2>/dev/null || :
systemctl list-units --all 'vnc*' 'tigervnc*' 'xrdp*' --no-pager
```

On OpenRC hosts, use `rc-status` or `rc-service sshd status`. Check that a new SSH connection can be established, and that unrelated package inventories match before and after. Retained XFCE libraries, applications, or data alone do not imply a usable XFCE desktop. A remaining executable, session process, custom/source installation or stale session definition requires a separate check. Do not claim all XFCE files are deleted based on a PATH check alone.

## 8. Server Launcher implementation recommendations

1. Detect `/etc/os-release`, installed packages, core binaries, and active XFCE sessions. Do not infer a complete XFCE installation from a metapackage alone. Check package ownership of binaries (`dpkg -S`, `rpm -qf`, `pacman -Qo`, `apk info --who-owns`, or Portage ownership tools). Source builds/custom prefixes require manual removal using the original install manifest/build procedure; never recursively delete `/usr/local`.
2. Separate the actions **Uninstall XFCE**, **Reset XFCE settings**, and **Uninstall RDP/VNC**. Do not chain them together automatically.
3. Offer dry-run output and precise package selections for confirmation. For ordinary RPM systems, prefer a properly tested native DNF/Zypper solver integration if package-manager history is important; the strict RPM method is a deliberate conservative alternative. For APK and Gentoo require a reviewed transaction or manual mode.
4. Execute through SSH with secure privilege escalation. Do not log secrets. A package-manager lock is not a reason to kill a package manager or delete lock files. On cancellation/failure, rescan rather than assume rollback.
5. Report results using states such as `not_installed`, `preview_ready`, `blocked_active_session`, `manual_review_required`, `partial_removal`, `uninstalled`, `failed`. Script exit codes: 0 = preview/no matching targets/core removal check passed (distinguish via mode and rescan); 2 = unsupported/invalid invocation or package manager may also use 2; 3 = session safety check; 4 = policy/plan blocked; 5 = core executable remains; other errors can originate from package managers. Do not interpret status solely by numeric exit code.
6. Test clean install → preview → remove → rescan → repeat removal → reinstall in a VM for each target release, plus systems with a shared desktop, no XFCE, active sessions, third-party packages, and dependency conflicts. Confirm SSH access and XRDP/TigerVNC packages remain installed. Treat each OS as experimental until these tests pass.

## 9. Reference documentation

- Ubuntu package metadata: https://packages.ubuntu.com/noble/xfce4-session
- Debian XFCE wiki: https://wiki.debian.org/Xfce
- Debian XFCE metapackage: https://packages.debian.org/stable/xfce/xfce4
- Kali XFCE FAQ: https://www.kali.org/docs/general-use/xfce-faq/
- Fedora XFCE: https://fedoraproject.org/wiki/Xfce
- Fedora package metadata: https://packages.fedoraproject.org/pkgs/xfce4-session/xfce4-session/
- RPM erase and dependency options: https://rpm.org/docs/latest/man/rpm.8
- SUSE Zypper reference: https://documentation.suse.com/smart/systems-management/html/concept-zypper/concept-zypper.html
- Arch Pacman manual: https://man.archlinux.org/man/pacman.8
- Alpine APK handbook: https://docs.alpinelinux.org/user-handbook/0.1a/Working/apk.html
- AWS graphical desktop: https://docs.aws.amazon.com/linux/al2023/ug/graphical-desktop-al2023.html
- AWS SPAL package list: https://docs.aws.amazon.com/linux/al2023/release-notes/al-2023-spal-packages.html
- Gentoo XFCE metapackage: https://packages.gentoo.org/packages/xfce-base/xfce4-meta
- Portage emerge manual: https://github.com/gentoo/portage/blob/master/man/emerge.1
- Microsoft WSL commands: https://learn.microsoft.com/en-us/windows/wsl/basic-commands

**Validation limitation:** scripts are reference implementations, not executed on target operating systems. Source documentation was consulted for package names and package-manager behavior; release-specific dependencies and transaction output must be tested on real targets. The intended result is removal of the XFCE desktop/session, not deletion of every optional XFCE application or shared library.
