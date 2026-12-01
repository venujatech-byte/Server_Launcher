# Server Launcher — XRDP & TigerVNC uninstallation guide

**Scope:** All requested Linux distributions and Windows editions.  
**Purpose:** Remove remote desktop servers and, optionally, their configuration for clean installation testing.  
**Status:** Reference instructions, not a tested automated uninstaller. Package names and service units vary by repository, architecture, release, and installation method. The listed releases are the requested targets, not a certification of availability or compatibility.

## 1. OS coverage

| OS | Releases | Removal method | Notes |
|---|---|---|---|
| Ubuntu | 22.04, 24.04, 26.04 LTS | APT | XRDP and TigerVNC packages |
| Debian | 12, 13 | APT | XRDP and TigerVNC packages |
| Kali Linux | Rolling | APT | XRDP and TigerVNC packages |
| AlmaLinux | 8, 9 | DNF | Installed RPMs, including EPEL packages |
| Rocky Linux | 8, 9 | DNF | Installed RPMs, including EPEL packages |
| Oracle Linux | 8, 9 | DNF | Installed RPMs; repositories vary |
| CentOS Stream | 9 | DNF | Installed RPMs, including EPEL packages |
| Fedora | 44, 45 | DNF | Installed RPMs; server subpackages vary |
| openSUSE Leap | 16.0, 16.1 | Zypper | Review custom session/socket setup manually |
| openSUSE Tumbleweed | Rolling | Zypper | Review custom session/socket setup manually |
| Arch Linux | Rolling | Pacman | XRDP manual/AUR; TigerVNC package |
| Alpine Linux | 3.24 | APK | OpenRC startup cleanup is manual |
| Amazon Linux | 2023 | DNF | XRDP manual; TigerVNC RPMs |
| Gentoo | Rolling | Portage / original installer | Both manual in Server Launcher |
| Windows Server | 2019, 2022, 2025 | PowerShell / vendor uninstaller | Built-in RDP, not XRDP |
| Windows 11 Pro | Listed Pro builds | PowerShell / vendor uninstaller | Built-in RDP, not XRDP |

## 2. Before uninstalling (all Linux systems)

- Connect through SSH or the local/cloud console, **not through the RDP/VNC session you are about to remove**. Warn connected users and save their work.
- Run administrative commands with `sudo` or as root if `sudo` is not installed. For user-session commands, use the actual session owner, not root.
- Keep SSH, desktop environments (XFCE/GNOME/KDE), Xorg, display managers, and unrelated remote access tools unless separately requested.
- The package removal examples remove both servers and their matching installed client/helper packages. To retain the client or only remove one server, select only the relevant names from the inventory. Do not automatically accept dependency removals.
- Back up configuration if you need a rollback. A package reinstall alone will not restore deleted passwords and settings.

Identify the OS and service manager:

```sh
cat /etc/os-release
ps -p 1 -o comm=
command -v systemctl
command -v rc-service
```

### 2.1 Stop systemd services (most distributions)

List installed and active units, including instantiated services, sockets, and user-defined names:

```sh
systemctl list-unit-files --no-pager | grep -Ei 'xrdp|vnc'
systemctl list-units --all --no-pager | grep -Ei 'xrdp|vnc'
```

For XRDP, disable and stop the following **if present** (a missing unit is not a removal failure):

```sh
sudo systemctl disable --now xrdp.service
sudo systemctl disable --now xrdp-sesman.service
```

For TigerVNC, use the exact unit names from the inventory. Examples, not universal names:

```sh
sudo systemctl disable --now vncserver@:1.service
# Other possible names: tigervncserver@:1.service, xvnc.socket,
# xvnc@...service, or a custom Server Launcher unit.
```

Disable any confirmed TigerVNC socket/timer activation before stopping the associated services. Stop all actual instances, not just the example display `:1`. Check `systemctl cat UNIT` to confirm ownership; do not disable other VNC implementations. For static/generated units, stopping them and removing their confirmed activation source is sufficient; they may not support `disable`.

Check the session owner's user-level systemd manager if applicable (run as that user in a working user session):

```sh
systemctl --user list-unit-files --no-pager | grep -Ei 'xrdp|vnc'
systemctl --user list-units --all --no-pager | grep -Ei 'xrdp|vnc'
# Example only, if that exact unit exists:
systemctl --user disable --now vncserver@:1.service
```

A failed user-bus connection means user services were not checked, not that none exist.

### 2.2 Stop manually launched VNC sessions

Before removing the executables, run as each VNC session owner. Use whichever wrapper is installed:

```sh
vncserver -list
vncserver -kill :1
# Debian-family alternative:
tigervncserver -list
tigervncserver -kill :1
```

Substitute each actual display number. Some versions have no wrapper or use a different session launcher. Check remaining processes:

```sh
ps -eo user,pid,args | grep -Ei '[X]tigervnc|[X]vnc|[x]0vncserver|[w]0vncserver|[v]ncsession|[x]rdp'
```

For a remaining manually launched process, verify its executable and PID, then send `TERM` to that exact PID (example: `sudo kill -TERM 1234`). Do not kill ordinary Xorg sessions or unrelated VNC servers. Do not use a broad `pkill -f vnc`.

## 3. Ubuntu, Debian and Kali Linux — APT

**Targets:** Ubuntu 22.04/24.04/26.04 LTS; Debian 12/13; Kali Rolling.

Server Launcher’s Linux package review offers **Uninstall** and **Uninstall & Delete Data** for XRDP and TigerVNC where automatic removal is available. Ordinary uninstall keeps the package manager’s normal configuration behavior. APT reset purges the selected server package after previewing the same target set. For example, XRDP reset uses:

```sh
sudo -n -- env DEBIAN_FRONTEND=noninteractive \
  apt-get -o DPkg::Lock::Timeout=60 -o APT::Get::AutomaticRemove=false purge -y xrdp
```

TigerVNC reset substitutes `tigervnc-standalone-server` on APT. On RPM, Pacman and APK hosts the reset uses the normal native removal plan and adds only verified file cleanup. The confirmation lists each command. The app can remove unchanged session files it created, the verified XRDP startup guard on APT hosts, and a detected owner-only TigerVNC password file at the SSH user’s known path. Password removal applies only to that server-side file. Custom overrides, configuration backups, shared desktops, and unrelated packages remain outside the cleanup.

When the scan can identify the SSH user’s manual TigerVNC displays or a mapped systemd display, the removal plan lists and stops them. A fresh scan must confirm the host has no remaining VNC listeners, displays, processes, or active/enabled VNC service before the package command runs. Use the manual workflow for sessions owned by someone else, ambiguous service states, and vendor or source installations.

After a verified XRDP or TigerVNC uninstall on APT, the action window offers an optional review of packages APT now reports unused. All choices start unchecked. APT reports the whole host’s unused packages, so the list may include packages unrelated to the server just removed. The app rechecks the chosen names and previews the exact removal transaction before removing anything. Dependency removal appends output to the same terminal log.

List installed packages and leftover dpkg configuration records:

```sh
dpkg-query -W -f='${db:Status-Abbrev} ${binary:Package}\n' | 
  grep -E '^(ii|rc) +(xrdp($|[-:]| )|xorgxrdp($|[-:]| )|tigervnc($|[-:]| ))'
```

Example removal commands (omit any unavailable or unneeded package names):

```sh
sudo apt purge xrdp xorgxrdp
sudo apt purge tigervnc-standalone-server tigervnc-common tigervnc-tools
# Optional, if installed:
sudo apt purge tigervnc-scraping-server tigervnc-viewer
```

For a complete removal of matching installed packages and residual dpkg config records, the following POSIX-shell snippet builds the exact package list from dpkg. It includes architecture suffixes and also removes matching client/debug packages. APT asks for confirmation:

```sh
pkgs=$(dpkg-query -W -f='${db:Status-Abbrev} ${binary:Package}\n' | 
  awk '$1 == "ii" || $1 == "rc" { if ($2 ~ /^(xrdp|xorgxrdp|tigervnc)([-:]|$)/) print $2 }')
if [ -n "$pkgs" ]; then
    printf '%s\n' "$pkgs"
    # Intentional word splitting: dpkg package names cannot contain whitespace.
    sudo apt purge $pkgs
fi
```

Optional dependency cleanup: first inspect `apt -s autoremove --purge`. Only run `sudo apt autoremove --purge` if everything in its proposed removal list is expendable. It can include desktop packages installed as dependencies. No autoremove is required to uninstall the servers.

Continue with section 10 (optional configuration cleanup) and section 11 (verification).

## 4. AlmaLinux, Rocky Linux, Oracle Linux, CentOS Stream and Fedora — DNF

**Targets:** AlmaLinux/Rocky Linux/Oracle Linux 8/9; CentOS Stream 9; Fedora 44/45.

Inventory RPMs (works even if the original EPEL or other repository is now disabled):

```sh
rpm -qa --qf '%{NAME}\n' | grep -E '^(xrdp|xorgxrdp|tigervnc)(-|$)' | sort -u
```

Possible package names include `xrdp`, `xrdp-selinux`, `xorgxrdp`, `tigervnc-server`, `tigervnc-server-minimal`, `tigervnc-x11-server`, `tigervnc-common` and `tigervnc` (client). Not all exist on every release.

Example commands, using only detected packages:

```sh
sudo dnf remove --noautoremove xrdp xorgxrdp
sudo dnf remove --noautoremove tigervnc-server tigervnc-server-minimal
```

Complete removal based on the installed RPM inventory:

```sh
pkgs=$(rpm -qa --qf '%{NAME}\n' | grep -E '^(xrdp|xorgxrdp|tigervnc)(-|$)' | sort -u)
if [ -n "$pkgs" ]; then
    printf '%s\n' "$pkgs"
    sudo dnf remove --noautoremove $pkgs
fi
```

`--noautoremove` avoids automatic removal of now-unused dependencies. Required reverse dependencies may still be proposed for removal; review the transaction. If a DNF implementation does not accept this option, check its help rather than silently dropping the safeguard.

Do not remove EPEL, SELinux itself, or the desktop environment. Package-managed XRDP SELinux policy should be removed with its package. Custom SELinux rules and firewalld changes are reviewed in section 10.

## 5. openSUSE Leap and Tumbleweed — Zypper

**Targets:** Leap 16.0/16.1; Tumbleweed Rolling.

TigerVNC can be split into X server and viewer RPMs with names different from Fedora. Detect the actual installed packages:

```sh
rpm -qa --qf '%{NAME}\n' | grep -E '^(xrdp|xorgxrdp|tigervnc|xorg-x11-Xvnc)(-|$)' | sort -u
```

Example removal (select installed packages only):

```sh
sudo zypper remove xrdp xorgxrdp
sudo zypper remove tigervnc xorg-x11-Xvnc
```

Complete removal of matching RPMs:

```sh
pkgs=$(rpm -qa --qf '%{NAME}\n' | grep -E '^(xrdp|xorgxrdp|tigervnc|xorg-x11-Xvnc)(-|$)' | sort -u)
if [ -n "$pkgs" ]; then
    printf '%s\n' "$pkgs"
    sudo zypper remove $pkgs
fi
```

Do not use `--clean-deps` by default. Review dependent packages. Check custom Xvnc socket activation, YaST Remote Administration, display-manager integration and `/etc/xinetd.d/` if applicable. Undo only changes introduced for TigerVNC; do not remove the display manager or disable unrelated xinetd services. Package availability in each listed Leap release has not been individually verified; the installed RPM inventory is authoritative.

## 6. Arch Linux — Pacman / AUR

**Target:** Arch Rolling.

```sh
pacman -Qq | grep -E '^(xrdp|xorgxrdp|tigervnc)(-|$)'
```

TigerVNC from the normal package repository:

```sh
sudo pacman -R tigervnc
```

XRDP and xorgxrdp installed via AUR, `makepkg -i`, or another Pacman-compatible package can also be removed through Pacman. Select the exact installed names (including `-git` variants if present):

```sh
sudo pacman -R xrdp xorgxrdp
```

Complete matching package removal, if desired:

```sh
pkgs=$(pacman -Qq | grep -E '^(xrdp|xorgxrdp|tigervnc)(-|$)')
if [ -n "$pkgs" ]; then
    printf '%s\n' "$pkgs"
    sudo pacman -R $pkgs
fi
```

Do not use `-Rdd` or cascading removal to bypass dependencies. Pacman may leave modified config files as `.pacsave`; review those manually. If XRDP was installed directly from source and is not registered with Pacman, follow section 9 instead. This does not change the Server Launcher manual-only classification for XRDP.

## 7. Alpine Linux — APK and OpenRC

**Target:** Alpine 3.24.

Use a root shell if `sudo` is not installed. Inventory OpenRC services and runlevels:

```sh
rc-status -a
rc-update show
ls /etc/init.d | grep -Ei 'xrdp|vnc'
```

Stop and remove the exact existing service from each runlevel in which it was registered. Examples (run as root, only if the service exists):

```sh
rc-service xrdp stop
rc-update del xrdp default
# If present as a separate service:
rc-service xrdp-sesman stop
rc-update del xrdp-sesman default
# If present under this name:
rc-service tigervnc stop
rc-update del tigervnc default
```

Custom VNC init scripts and named instances must be handled by their actual names. Repeat for any runlevel shown in `rc-update show`. Stop manually launched sessions as in section 2.2.

Inventory installed packages (run as root or an ordinary user):

```sh
apk info | grep -E '^(xrdp|xorgxrdp|tigervnc)(-|$)'
```

Possible packages: `xrdp`, `xrdp-openrc`, `xorgxrdp` if available, `tigervnc`, `tigervnc-openrc`, `tigervnc-client`, documentation and language subpackages.

Example removal as root (only names that exist):

```sh
apk del xrdp xrdp-openrc
apk del tigervnc tigervnc-openrc tigervnc-client
```

Complete matching package removal as root:

```sh
pkgs=$(apk info | grep -E '^(xrdp|xorgxrdp|tigervnc)(-|$)')
if [ -n "$pkgs" ]; then
    printf '%s\n' "$pkgs"
    apk del --simulate $pkgs
    # Review the simulation before running the next command.
    apk del $pkgs
fi
```

APK can remove unneeded dependencies and retain packages still required by other installed software; verify the result. Review custom `/etc/init.d/`, `/etc/conf.d/` files and `.apk-new`/backup files. Do not delete package-owned init scripts manually before package removal. OpenRC does not use `systemctl daemon-reload`.

## 8. Amazon Linux 2023 — DNF; XRDP manual

AWS provides TigerVNC packages on AL2023. Detect what is installed on the actual instance:

```sh
rpm -qa --qf '%{NAME}\n' | grep -E '^(xrdp|xorgxrdp|tigervnc)(-|$)' | sort -u
```

Remove TigerVNC (only detected names):

```sh
sudo dnf remove --noautoremove tigervnc-server
# If present, include other matching TigerVNC packages from the inventory.
```

The inventory-based DNF removal snippet in section 4 also applies. If XRDP was installed from an external RPM, remove that registered package with DNF after reviewing its dependencies. If it was compiled or copied manually, follow section 9. Do not assume XRDP is available in the standard AL2023 repositories, and do not enable EPEL for the purpose of uninstalling it.

Inspect EC2 security groups for any RDP/VNC rules you created specifically for this setup; leave shared rules and SSH access intact.

## 9. Gentoo and manual/source installations

### 9.1 Gentoo Rolling — Portage

Gentoo may use systemd or OpenRC. Follow the appropriate service shutdown instructions above. Both servers remain manual workflows in Server Launcher.

Check the installed Portage database:

```sh
ls -d /var/db/pkg/*/xrdp-* /var/db/pkg/*/xorgxrdp-* /var/db/pkg/*/tigervnc-* 2>/dev/null
```

TigerVNC uses the atom `net-misc/tigervnc`. If installed, preview dependency-aware removal, including deselection from the world set where applicable:

```sh
sudo emerge --ask --depclean net-misc/tigervnc
```

For XRDP/xorgxrdp installed from an overlay, substitute the exact category/package from the database, for example `sudo emerge --ask --depclean net-misc/xrdp` **only if that atom exists locally**. Remove the backend first if it depends on XRDP. Review the proposed transaction and verify whether the target was removed. If still required by another installed package, resolve that dependency deliberately. Avoid `emerge --unmerge` as the default because it does not check reverse dependencies. Do not run global depclean merely to remove remote desktop software.

### 9.2 Manual builds (any Linux OS)

1. Stop services, sockets and sessions first.
2. Identify the installed executable locations and determine whether the package manager owns them (`dpkg -S PATH`, `rpm -qf PATH`, `pacman -Qo PATH`, `apk info --who-owns PATH`, or Gentoo package ownership tools).
3. If package-owned, use the corresponding package manager, not manual file deletion.
4. For a source installation, locate the original build tree, version, prefix, build options and installation manifest. If that exact build has a documented uninstall target, review it (e.g. `make -n uninstall` for a supported Makefile) before running `sudo make uninstall`. Do not assume every build has an uninstall target; a dry run is not a security sandbox.
5. For CMake or archive/manual copies, use the original install manifest or exact copied-file list. Review each path, including symlinks and shared directories, before deletion. No manifest means manual investigation, not guessing a list of files to remove.
6. Remove only confirmed custom service/init files and application-created configuration; reload the service manager if needed.

Useful discovery commands:

```sh
for exe in xrdp xrdp-sesman Xvnc Xtigervnc x0vncserver w0vncserver vncserver tigervncserver vncsession vncpasswd tigervncpasswd; do
    command -v "$exe" || :
done
```

Check `/usr/local/bin`, `/usr/local/sbin`, `/usr/local/lib`, `/usr/local/etc`, `/opt` and the original installation prefix as appropriate. Never recursively delete a shared prefix.

## 10. Optional Linux configuration cleanup (clean reinstall)

Perform after stopping sessions and removing packages. This section deletes settings and passwords; it is not necessary for ordinary package removal. Back up anything you want to preserve. `sudo` examples can be run directly as root on systems without sudo.

### 10.1 System-level files

Inspect these paths before removing them. Confirm that they are dedicated to the software being removed, are not shared, and do not contain mounted directories or files to preserve.

```sh
sudo ls -ld /etc/xrdp /etc/tigervnc /etc/vnc /var/log/xrdp.log /var/log/xrdp-sesman.log 2>/dev/null
```

If dedicated to these servers and no longer needed:

```sh
sudo rm -rf -- /etc/xrdp /etc/tigervnc
sudo rm -f -- /var/log/xrdp.log /var/log/xrdp-sesman.log
```

`/etc/vnc` may be shared by other VNC software; inspect individual files and delete only those confirmed as TigerVNC-owned. Review XRDP/TigerVNC `.rpmsave`, `.rpmnew`, `.pacsave`, `.apk-new`, rotated logs and custom install prefixes individually. Preserve logs if needed for troubleshooting or audit. Do not remove shared TLS keys or certificates, `/etc/ssl`, `/etc/pam.d`, or general X11 configuration.

### 10.2 User-level TigerVNC files

Run as **each actual VNC user**, not as root and not through `sudo` with root's home directory. Verify `HOME` and XDG variables refer to the intended account and configuration. Do not follow unexpected symlinks or delete shared/mounted paths.

```sh
id
printf 'HOME=%s\nXDG_CONFIG_HOME=%s\nXDG_STATE_HOME=%s\n' "$HOME" "${XDG_CONFIG_HOME:-}" "${XDG_STATE_HOME:-}"
```

Legacy password location: `~/.vnc/passwd`. XDG password location: `~/.config/tigervnc/passwd` by default. Newer releases also store logs/state under `~/.local/state/tigervnc`.

To delete default locations after inspection:

```sh
rm -rf -- "$HOME/.vnc" "$HOME/.config/tigervnc" "$HOME/.local/state/tigervnc"
```

`~/.vnc` can also be used by other VNC software; if shared, delete only confirmed TigerVNC files. If the user has non-default `XDG_CONFIG_HOME` or `XDG_STATE_HOME`, inspect the corresponding `tigervnc` subdirectories and remove them manually if dedicated. Explicitly configured `-rfbauth`/password paths need separate review. Do not delete `.Xauthority`, `.xsession`, `.xinitrc`, `.Xclients`, or desktop settings wholesale; restore only known changes made for this setup.

### 10.3 Custom services and Server Launcher artifacts

For systemd hosts, inspect custom unit files and overrides:

```sh
sudo find /etc/systemd/system -iname '*xrdp*' -o -iname '*vnc*'
systemctl cat xrdp.service
```

Earlier Server Launcher installation commands can create `/etc/systemd/system/xrdp.service.d/00-server-launcher-install.conf` as an installation guard, and `/etc/xrdp/xrdp.ini.server-launcher-original` as a backup. After XRDP is removed and any backup is preserved as desired, remove the guard if confirmed app-created:

```sh
sudo rm -f -- /etc/systemd/system/xrdp.service.d/00-server-launcher-install.conf
sudo rmdir /etc/systemd/system/xrdp.service.d 2>/dev/null || true
```

For other custom XRDP/VNC units and drop-ins, disable/stop first, then delete exact files confirmed to belong to the removed software. For OpenRC, use `rc-service` and `rc-update` before deleting confirmed custom init/config scripts. Check user unit files, desktop autostart, cron, and other supervisors for app-created entries. Do not remove unrelated overrides.

After systemd cleanup:

```sh
sudo systemctl daemon-reload
```

User units may require `systemctl --user daemon-reload` in their respective user sessions. Avoid resetting all failed units globally just to clear a remote desktop service.

### 10.4 Firewall and security configuration

Inspect only the firewall system actually used:

```sh
sudo ufw status numbered
sudo firewall-cmd --list-all-zones
sudo nft list ruleset
```

These are alternatives; not all commands are installed. For firewalld, check runtime and permanent rules (and the correct zone). Remove only rules that were introduced for XRDP/TigerVNC, including custom ports or cloud security-group rules, preserving SSH and any shared rules. For SELinux, review custom port mappings or policy modules if explicitly added for these servers. Do not disable SELinux, reset the firewall, or remove shared certificates/groups/accounts automatically. Close any application-owned SSH forwarding session separately.

## 11. Linux post-removal verification (all distributions)

1. Repeat the OS-specific package inventory; verify the intended packages are no longer installed. An APT `rc` entry means configuration remains, not that the executable package remains installed.
2. Repeat systemd/OpenRC and user-service inventories and the process checks from section 2. Disabled templates or unrelated VNC products are not proof that TigerVNC is still active; investigate what remains.
3. Check executable paths:

```sh
for exe in xrdp xrdp-sesman Xvnc Xtigervnc x0vncserver w0vncserver vncserver tigervncserver vncsession vncpasswd tigervncpasswd vncviewer; do
    command -v "$exe" || :
done
```

4. Inspect listening TCP and UDP sockets (as root, or with sudo):

```sh
sudo ss -lntup
# Default RDP and common VNC ports only:
sudo ss -lntup | grep -E ':(3389|59[0-9]{2})([[:space:]]|$)'
```

If `ss` is unavailable, use an installed equivalent such as `netstat -lntup`. Check custom ports and port owners, not just the defaults. A listener could belong to a different application or an SSH tunnel. No output from a successful check means no matching listener at that moment, not proof of total removal. If the command is unavailable or permission is insufficient, report verification as incomplete.

| Default port | Typical purpose |
|---|---|
| TCP 3389 | RDP (XRDP on Linux) |
| TCP 5900 | VNC display :0 |
| TCP 5901 | VNC display :1 |
| TCP 5902 | VNC display :2 |
| TCP 5900 + display number | Typical VNC convention; can be overridden |

A reboot is optional on Linux, not normally required. Do not reboot automatically. Check again after a planned reboot if verifying persistence across restarts.

## 12. Windows Server 2019, 2022, 2025 and Windows 11 Pro

Windows has built-in Microsoft Remote Desktop, not XRDP. Disabling incoming RDP, uninstalling optional RDS server roles, and removing the Remote Desktop client are distinct actions. Do not delete the built-in TermService service or system binaries. Run PowerShell as Administrator from a local console or a separate authorized management connection.

### 12.1 Disable incoming Remote Desktop (Server and Pro)

In Settings, turn Remote Desktop off (or use System Properties > Remote). PowerShell equivalent for the local setting:

```powershell
Set-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server' `
    -Name fDenyTSConnections -Value 1
```

Inspect related firewall rules; the display group can be localized:

```powershell
Get-NetFirewallRule -DisplayGroup 'Remote Desktop' -ErrorAction SilentlyContinue |
    Select-Object Name, Enabled, Profile
```

On an English-language system, if the group is confirmed and you intend to disable its inbound access, use:

```powershell
Disable-NetFirewallRule -DisplayGroup 'Remote Desktop'
```

On other languages, select the appropriate exact rule names after inspection. Group Policy or MDM can override the local setting; managed servers require the responsible administrator to change policy. This is a disable action, not an XRDP package uninstall. Existing sessions may require separate logoff/termination; preserve active work.

### 12.2 Optional RDS roles — Windows Server only

Use only if optional Remote Desktop Services roles were installed and are no longer needed. On a managed RDS deployment, remove the server/role from the deployment using the appropriate Server Manager RDS workflow first; coordinate with its administrator.

```powershell
Get-WindowsFeature -Name RDS* | Where-Object Installed |
    Format-Table Name, DisplayName
```

Example: preview and remove only the confirmed Remote Desktop Session Host role on a standalone server:

```powershell
Uninstall-WindowsFeature -Name RDS-RD-Server -WhatIf
Uninstall-WindowsFeature -Name RDS-RD-Server -Confirm
```

Do not remove licensing, gateway, broker, web access or other shared roles without reviewing deployment impact. Restart only if required and approved. Windows 11 Pro does not use this Server Manager role-removal procedure. Removing RDS roles does not necessarily disable ordinary administrative RDP; verify section 12.1 separately.

### 12.3 TigerVNC for Windows — vendor uninstall

TigerVNC's upstream Windows server (WinVNC) is no longer officially supported. A Windows installation may be viewer-only, an older server, or a third-party build. Treat removal as manual/vendor-specific.

Inventory the installed programs and possible VNC services:

```powershell
$paths = @(
    'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
Get-ItemProperty -Path $paths -ErrorAction SilentlyContinue |
    Where-Object { $_.DisplayName -match 'TigerVNC' } |
    Select-Object DisplayName, DisplayVersion, Publisher, InstallLocation, UninstallString

Get-CimInstance Win32_Service |
    Where-Object { $_.Name -match 'vnc' -or $_.DisplayName -match 'vnc' -or $_.PathName -match 'winvnc|tigervnc' } |
    Select-Object Name, DisplayName, State, StartMode, PathName
```

Inspect the executable path and vendor before stopping any service. If needed, stop the exact confirmed TigerVNC service (`Stop-Service -Name 'ACTUAL_SERVICE_NAME'`, replacing the placeholder). Close standalone viewer/server processes before uninstalling.

Preferred removal:

- Windows 11: Settings > Apps > Installed apps > TigerVNC > Uninstall.
- Windows Server with Desktop Experience: Control Panel > Programs and Features > TigerVNC > Uninstall.
- Server Core or scripted installations: use the verified vendor uninstall command or the same package manager that installed it. Inspect the recorded `UninstallString`; do not blindly execute registry strings or assume silent flags.

If WinGet is installed and recognizes the package:

```powershell
winget list --name TigerVNC
# Replace the placeholder with the exact ID returned by the list:
winget uninstall --id '<DETECTED_ID>' --exact
```

WinGet is not guaranteed on every Windows Server version. Do not install it solely to uninstall an application if the vendor uninstaller is available. For portable builds, stop processes and any confirmed custom service/task, then remove the exact extracted files. Leave other vendors such as RealVNC, TightVNC and UltraVNC untouched.

### 12.4 Optional Windows cleanup and verification

Inspect any leftover TigerVNC-specific installation directory, vendor settings, startup entries, firewall rules, tasks and service registrations. Do not automatically delete registry trees or user profiles. Delete only confirmed TigerVNC artifacts after uninstall; use the vendor service-unregistration process for a verified leftover service.

```powershell
Get-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server' -Name fDenyTSConnections
Get-Service -Name TermService -ErrorAction SilentlyContinue
Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue |
    Where-Object { $_.LocalPort -eq 3389 -or ($_.LocalPort -ge 5900 -and $_.LocalPort -le 5999) } |
    Select-Object LocalAddress, LocalPort, OwningProcess
Get-NetUDPEndpoint -ErrorAction SilentlyContinue |
    Where-Object { $_.LocalPort -eq 3389 -or ($_.LocalPort -ge 5900 -and $_.LocalPort -le 5999) } |
    Select-Object LocalAddress, LocalPort, OwningProcess
```

Repeat the installed-program and VNC service inventories; verify custom ports and effective policy as well. `TermService` may still exist or run after disabling incoming RDP; that is expected for a built-in component. Do not classify it as an uninstallation failure. If required, test from an authorized remote client that new connections are denied. Reboot only when necessary and approved.

## 13. Suggested Server Launcher implementation rules

| Step | Expected behavior |
|---|---|
| Detect | Read OS ID/version, init system, installed package ownership, services and session state |
| Plan | Present exact packages and app-owned artifacts to be removed; distinguish server/client removal |
| Confirm | Explicit user approval, with separate opt-in for config/password deletion |
| Stop | Stop target sessions, services and socket activation; preserve SSH |
| Remove | Use native package manager for package-owned files; manual workflow for untracked builds |
| Clean | Remove only confirmed application-owned artifacts when authorized |
| Verify | Recheck packages, processes, services, executables and listening ports |
| Report | Distinguish complete, already absent, partial, manual required and failed/unknown |

- Do not run the Markdown as a single script. Commands are grouped by OS and some are examples requiring substitution.
- Keep package uninstall, configuration deletion and desktop removal as separate operations. Never automatically remove the desktop environment or SSH.
- For automation, use exact package arguments from a validated inventory rather than raw user-controlled shell strings. Use the package manager's transaction preview and approved dependency-removal policy.
- No installed packages is not proof of no manual installation. No listening default port is not proof of no remote desktop service.
- Treat manual/AUR/overlay/custom builds and Windows vendor removal according to the original installation method. Do not promote any target's experimental/manual support status to production-ready based on this document.
- Run test installations and removals on disposable VMs for each target release, including already-absent packages, preserved user data, multiple displays, custom ports, service-stop failures, dependency conflicts, and repeated uninstallation.

## 14. Reference links

These references support package naming, platform differences and configuration paths. The procedures above are adapted for removal and have not been executed on each OS release.

- XRDP upstream and packaging overview: https://github.com/neutrinolabs/xrdp
- Debian XRDP package: https://packages.debian.org/trixie/net/xrdp
- Fedora TigerVNC package family: https://packages.fedoraproject.org/pkgs/tigervnc/
- openSUSE XRDP/Xvnc package context: https://rpmfind.net/linux/RPM/opensuse/tumbleweed/x86_64/xrdp-0.10.6.1-1.1.x86_64.html
- openSUSE upstream build notes: https://github.com/neutrinolabs/xrdp/wiki/Building-on-openSUSE
- Arch TigerVNC package: https://archlinux.org/packages/extra/x86_64/tigervnc/
- Arch XRDP (AUR): https://wiki.archlinux.org/title/Xrdp
- Alpine package index: https://pkgs.alpinelinux.org/packages?branch=v3.24&name=tigervnc-openrc
- Alpine XRDP package example: https://pkgs.alpinelinux.org/package/v3.24/community/riscv64/xrdp
- AWS AL2023 TigerVNC configuration: https://docs.aws.amazon.com/linux/al2023/ug/vnc-configuration-al2023.html
- Gentoo TigerVNC package: https://packages.gentoo.org/packages/net-misc/tigervnc
- TigerVNC session configuration paths: https://tigervnc.org/doc/vncsession.html
- TigerVNC password path: https://tigervnc.org/doc/vncpasswd.html
- TigerVNC Windows server support status: https://github.com/TigerVNC/tigervnc/wiki/Setup-TigerVNC-server-%28Windows%29
- Microsoft RDP setting and policy: https://learn.microsoft.com/en-us/troubleshoot/windows-server/remote/rdp-error-general-troubleshooting
- Microsoft Server role removal: https://learn.microsoft.com/en-us/powershell/module/servermanager/uninstall-windowsfeature
- Microsoft WinGet uninstall: https://learn.microsoft.com/en-us/windows/package-manager/winget/uninstall
