set -u
export LC_ALL=C

clean() {
    printf '%s' "$1" | tr -d '\011\012\015' | sed 's/%/%25/g'
}

field() {
    printf 'SLD/1\tfield\t%s\t%s\t%s\n' "$1" "$2" "$(clean "$3")"
}

listener() {
    printf 'SLD/1\tlistener\t%s\t%s\t%s\t%s\t%s\t%s\n' \
        "$1" "$(clean "$2")" "$3" "$(clean "$4")" "$5" "$(clean "$6")"
}

display() {
    printf 'SLD/1\tdisplay\tvnc\t%s\t%s\t%s\n' \
        "$(clean "$1")" "$2" "$(clean "$3")"
}

profile_rdp_port=${1:-0}
profile_vnc_port=${2:-0}
printf 'SLD/1\tbegin\n'

os_field() {
    sed -n "s/^$1=//p" /etc/os-release 2>/dev/null | sed -n '1p' | sed 's/^"//; s/"$//'
}

os_id=$(os_field ID)
os_like=$(os_field ID_LIKE)
field host os_id "$os_id"
field host os_like "$os_like"
os_version=$(os_field VERSION_ID)
field host os_version "$os_version"
field host os_pretty_name "$(os_field PRETTY_NAME)"
if [ -d /run/systemd/system ]; then
    field host init systemd
elif [ -d /run/openrc ] && command -v rc-service >/dev/null 2>&1; then
    field host init openrc
elif [ -x /sbin/init ] || [ -x /usr/sbin/init ]; then
    field host init other
else
    field host init unknown
fi
ssh_user=$(id -un 2>/dev/null || true)
field host user "${ssh_user:-unknown}"
uid=$(id -u 2>/dev/null || true)
case "$uid" in ''|*[!0-9]*) ;; *) field host uid "$uid" ;; esac
passwordless_sudo=0
if command -v sudo >/dev/null 2>&1; then
    field host sudo_available 1
    if sudo -n true >/dev/null 2>&1; then
        passwordless_sudo=1
        field host passwordless_sudo 1
    else
        field host passwordless_sudo 0
    fi
else
    field host sudo_available 0
    field host passwordless_sudo 0
fi
package_manager=unknown
os_family=" $os_id $os_like "
case "$os_family" in
    *" ubuntu "*|*" debian "*)
        if command -v apt-get >/dev/null 2>&1; then package_manager=apt; fi
        ;;
    *" fedora "*|*" rhel "*|*" centos "*|*" amzn "*)
        if command -v dnf >/dev/null 2>&1; then package_manager=dnf
        elif command -v yum >/dev/null 2>&1; then package_manager=yum
        fi
        ;;
    *" opensuse "*|*" opensuse-leap "*|*" opensuse-tumbleweed "*|*" suse "*|*" sles "*)
        if command -v zypper >/dev/null 2>&1; then package_manager=zypper; fi
        ;;
    *" arch "*)
        if command -v pacman >/dev/null 2>&1; then package_manager=pacman; fi
        ;;
    *" alpine "*)
        if command -v apk >/dev/null 2>&1; then package_manager=apk; fi
        ;;
esac
field host package_manager "$package_manager"

rpm_rdp_package_query_complete=0
rpm_rdp_selinux_available=unknown
rpm_rdp_available=$(case "$package_manager" in
    dnf)
        if command -v dnf5 >/dev/null 2>&1; then
        dnf5 --cacheonly repoquery --available --queryformat='%{name}' xrdp xorgxrdp xrdp-selinux pipewire-module-xrdp pulseaudio-module-xrdp tigervnc-server tigervnc-x11-server xorg-x11-Xvnc 2>/dev/null
        else
            dnf --cacheonly repoquery --available --qf '%{name}' xrdp xorgxrdp xrdp-selinux pipewire-module-xrdp pulseaudio-module-xrdp tigervnc-server tigervnc-x11-server xorg-x11-Xvnc 2>/dev/null
        fi
        ;;
    yum) yum --cacheonly repoquery --available --qf '%{name}' xrdp xorgxrdp xrdp-selinux pipewire-module-xrdp pulseaudio-module-xrdp tigervnc-server tigervnc-x11-server xorg-x11-Xvnc 2>/dev/null ;;
    *) false ;;
esac)
if [ "$?" -eq 0 ]; then
    rpm_rdp_package_query_complete=1
    field host rpm_rdp_package_query_complete 1
    field host rpm_vnc_package_query_complete 1
    for package in xrdp xorgxrdp xrdp-selinux; do
        if printf '%s\n' "$rpm_rdp_available" | awk -v package="$package" '$0 == package { found=1 } END { exit !found }'; then
            field host rpm_rdp_available_package "$package"
            if [ "$package" = xrdp-selinux ]; then rpm_rdp_selinux_available=1; fi
        elif [ "$package" = xrdp-selinux ]; then
            rpm_rdp_selinux_available=0
        fi
    done
    for package in pipewire-module-xrdp pulseaudio-module-xrdp; do
        if printf '%s\n' "$rpm_rdp_available" | awk -v package="$package" '$0 == package { found=1 } END { exit !found }'; then
            field host rpm_rdp_available_package "$package"
        fi
    done
    for package in tigervnc-server tigervnc-x11-server xorg-x11-Xvnc; do
        if printf '%s\n' "$rpm_rdp_available" | awk -v package="$package" '$0 == package { found=1 } END { exit !found }'; then
            field host rpm_vnc_available_package "$package"
        fi
    done
fi

case "$os_id:$package_manager" in
    almalinux:dnf|rocky:dnf|centos:dnf|ol:dnf|rhel:dnf|almalinux:yum|rocky:yum|centos:yum|ol:yum|rhel:yum)
        if repositories=$("$package_manager" --cacheonly repolist --enabled 2>/dev/null); then
            extras=$(printf '%s\n' "$repositories" | awk '
                $1 ~ /^(epel|epel-next|crb|powertools|ol[89]_developer_EPEL|ol[89]_codeready_builder)$/ && !seen[$1]++ {
                    printf "%s%s", sep, $1; sep=", "
                }
            ')
            field host enabled_extra_repositories "$extras"
        fi
        builder=
        version=$(os_field VERSION_ID)
        case "$os_id:${version%%.*}:$package_manager" in
            almalinux:8:dnf|rocky:8:dnf) builder=powertools ;;
            almalinux:9:dnf|rocky:9:dnf|centos:9:dnf) builder=crb ;;
            ol:8:dnf) builder=ol8_codeready_builder ;;
            ol:9:dnf) builder=ol9_codeready_builder ;;
        esac
        if [ -n "$builder" ] &&
           disabled_repositories=$(dnf --cacheonly repolist --disabled 2>/dev/null) &&
           printf '%s\n' "$disabled_repositories" | awk -v id="$builder" '$1 == id { found=1 } END { exit !found }'; then
            field host disabled_builder_repo "$builder"
        fi
        if groups=$("$package_manager" --cacheonly group list --ids --hidden 2>/dev/null); then
            group=$(printf '%s\n' "$groups" | awk '
                $NF == "(xfce-desktop)" || $1 == "xfce-desktop" { print "xfce-desktop"; exit }
            ')
            if [ -n "$group" ]; then field host dnf_xfce_group "$group"; fi
        fi
        ;;
esac

if [ "$os_id" = fedora ] && [ "$package_manager" = dnf ] && command -v dnf5 >/dev/null 2>&1; then
    if groups=$(dnf5 --cacheonly environment list xfce-desktop-environment 2>/dev/null) &&
       printf '%s\n' "$groups" | awk '$1 == "xfce-desktop-environment" { found=1 } END { exit !found }'; then
        field host dnf_xfce_group xfce-desktop-environment
    elif groups=$(dnf5 --cacheonly group list --hidden xfce-desktop 2>/dev/null) &&
         printf '%s\n' "$groups" | awk '$1 == "xfce-desktop" { found=1 } END { exit !found }'; then
        field host dnf_xfce_group xfce-desktop
    fi
fi

# Query the full installed set so a missing package and a failed query have different outcomes.
server_packages() {
    case "$package_manager" in
        apt) dpkg-query -W -f='${Package} ${db:Status-Status} ${Version}\n' ;;
        dnf|yum|zypper) rpm -qa --qf '%{NAME} %{VERSION}-%{RELEASE}\n' ;;
        pacman) pacman -Q ;;
        apk) apk list --installed ;;
        *) return 1 ;;
    esac
}

# Emit a completion marker only after the native package query succeeds.
package_rows=$(
    { server_packages 2>/dev/null && printf '%s\n' 'SLD-PACKAGES-OK'; } |
    awk -v manager="$package_manager" '
        $0 == "SLD-PACKAGES-OK" { print; next }
        manager == "apt" && $1 ~ /^(pipewire-module-xrdp|pulseaudio-module-xrdp)$/ {
            print "audio-state", $1, $2, $3; next
        }
        manager == "apt" && $2 != "installed" { next }
        manager == "apk" && match($1, /-[0-9]/) { $2=substr($1, RSTART+1); $1=substr($1, 1, RSTART-1) }
        $1 == "tigervnc" && manager != "pacman" && manager != "apk" { next }
        $1 ~ /^(epel-release|epel-next-release|oracle-epel-release-el[89]|xrdp|xrdp-openrc|xorgxrdp|xrdp-selinux|pipewire-module-xrdp|pulseaudio-module-xrdp|tigervnc|tigervnc-standalone-server|tigervnc-tools|tigervnc-server|tigervnc-server-minimal|tigervnc-x11-server|tigervnc-openrc|xorg-x11-Xvnc|dbus-x11|xclip|xfce4|xfce4-meta|xfce4-session|xfce4-panel|xfce4-settings|xfdesktop4|xfdesktop|xfwm4|xfce4-appfinder|kali-desktop-xfce)$/ {
            version = manager == "apt" ? $3 : $2
            if (version != "") print $1, version
        }
    '
)
package_scan_complete=0
case "$package_rows" in *SLD-PACKAGES-OK) package_scan_complete=1 ;; esac
field host package_scan_complete "$package_scan_complete"
if [ "$package_scan_complete" -eq 1 ]; then
    printf '%s\n' "$package_rows" | awk '
        $1 == "audio-state" && $3 == "installed" { print $2 "@" $4; next }
        $1 ~ /^(xrdp|xrdp-openrc|xorgxrdp|xrdp-selinux|pipewire-module-xrdp|pulseaudio-module-xrdp|tigervnc|tigervnc-standalone-server|tigervnc-tools|tigervnc-server|tigervnc-server-minimal|tigervnc-x11-server|tigervnc-openrc|xorg-x11-Xvnc|dbus-x11|xclip|xfce4|xfce4-meta|xfce4-session|xfce4-panel|xfce4-settings|xfdesktop4|xfdesktop|xfwm4|xfce4-appfinder|kali-desktop-xfce)$/ && $2 != "" { print $1 "@" $2 }
    ' |
    while IFS= read -r package; do field host installed_package "$package"; done
fi
if [ "$package_scan_complete" -eq 1 ]; then
    case "$os_id:$package_manager" in
        almalinux:dnf|rocky:dnf|centos:dnf)
            if printf '%s\n' "$package_rows" | awk '$1 == "epel-release" { found=1 } END { exit !found }'; then
                field host epel_release_installed 1
            else
                field host epel_release_installed 0
            fi
            if [ "$os_id" = centos ]; then
                if printf '%s\n' "$package_rows" | awk '$1 == "epel-next-release" { found=1 } END { exit !found }'; then
                    field host epel_next_release_installed 1
                else
                    field host epel_next_release_installed 0
                fi
            fi
            ;;
        ol:dnf)
            version=$(os_field VERSION_ID)
            case "${version%%.*}" in
                8|9)
                    if printf '%s\n' "$package_rows" | awk -v package="oracle-epel-release-el${version%%.*}" '$1 == package { found=1 } END { exit !found }'; then
                        field host epel_release_installed 1
                    else
                        field host epel_release_installed 0
                    fi
                    ;;
            esac
            ;;
    esac
fi
rdp_version=$(printf '%s\n' "$package_rows" | awk '$1 == "xrdp" { print $2; exit }')
if command -v xrdp >/dev/null 2>&1 || [ -n "$rdp_version" ]; then
    field rdp installed 1
elif [ "$package_scan_complete" -eq 1 ]; then
    field rdp installed 0
fi
field rdp version "$rdp_version"
if [ "$package_scan_complete" -eq 1 ] &&
   printf '%s\n' "$package_rows" | awk '$1 == "xorgxrdp" { backend=1 } $1 == "xrdp-selinux" { policy=1 } END { exit !(backend && policy) }'; then
    field host rpm_rdp_companions 1
elif [ "$package_scan_complete" -eq 1 ] && [ "$rpm_rdp_package_query_complete" -eq 1 ] &&
     [ "$rpm_rdp_selinux_available" = 0 ] &&
     printf '%s\n' "$package_rows" | awk '$1 == "xorgxrdp" { found=1 } END { exit !found }'; then
    field host rpm_rdp_companions 1
fi
if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
    frontend_state=unknown
    if frontend=$(systemctl show -p LoadState -p ActiveState -p UnitFileState xrdp.service 2>/dev/null); then
        frontend_load=$(printf '%s\n' "$frontend" | sed -n 's/^LoadState=//p')
        case "$frontend_load" in
            not-found)
                field rdp unit_present 0
                field rdp unit_active 0
                field rdp unit_enabled 0
                ;;
            loaded)
                field rdp unit_present 1
                frontend_state=$(printf '%s\n' "$frontend" | sed -n 's/^ActiveState=//p')
                case "$frontend_state" in
                    active) field rdp unit_active 1 ;;
                    inactive|failed) field rdp unit_active 0 ;;
                esac
                unit_file_state=$(printf '%s\n' "$frontend" | sed -n 's/^UnitFileState=//p')
                case "$unit_file_state" in
                    enabled|enabled-runtime) field rdp unit_enabled 1 ;;
                    disabled|static|masked|masked-runtime) field rdp unit_enabled 0 ;;
                esac
                ;;
        esac
        if backend=$(systemctl show -p LoadState -p ActiveState -p UnitFileState xrdp-sesman.service 2>/dev/null); then
            backend_load=$(printf '%s\n' "$backend" | sed -n 's/^LoadState=//p')
            case "$backend_load" in
                loaded) field host xrdp_sesman_unit_present 1 ;;
                not-found)
                    field host xrdp_sesman_unit_present 0
                    field host xrdp_sesman_unit_active 0
                    field host xrdp_sesman_unit_enabled 0
                    ;;
            esac
            backend_state=$(printf '%s\n' "$backend" | sed -n 's/^ActiveState=//p')
            if [ "$backend_load" != not-found ]; then
                case "$backend_state" in
                    active) field host xrdp_sesman_unit_active 1 ;;
                    inactive|failed) field host xrdp_sesman_unit_active 0 ;;
                esac
                backend_file_state=$(printf '%s\n' "$backend" | sed -n 's/^UnitFileState=//p')
                case "$backend_file_state" in
                    enabled|enabled-runtime) field host xrdp_sesman_unit_enabled 1 ;;
                    disabled|static|masked|masked-runtime) field host xrdp_sesman_unit_enabled 0 ;;
                esac
            fi
            case "$frontend_state:$backend_state" in
                failed:*|*:failed)
                    field rdp unit_failed 1
                    if command -v journalctl >/dev/null 2>&1; then
                        journalctl -u xrdp.service -u xrdp-sesman.service -n 20 --no-pager 2>/dev/null | sed 's/^/# RDP log /'
                    fi
                    ;;
            esac
        fi
    fi
elif [ -d /run/openrc ] && command -v rc-service >/dev/null 2>&1; then
    if rc-service -e xrdp >/dev/null 2>&1; then
        field rdp unit_present 1
        if rc-service xrdp status >/dev/null 2>&1; then field rdp unit_active 1; else field rdp unit_active 0; fi
        if command -v rc-update >/dev/null 2>&1; then
            if rc-update show 2>/dev/null | awk '$1 == "xrdp" { found=1 } END { exit !found }'; then
                field rdp unit_enabled 1
            else
                field rdp unit_enabled 0
            fi
        fi
    else
        field rdp unit_present 0
        field rdp unit_active 0
        field rdp unit_enabled 0
    fi
fi
# Match the packaged symlink without traversing the private key directory.
if [ "$package_manager" = apt ] && [ -r /etc/xrdp/xrdp.ini ]; then
    key_link=$(readlink /etc/xrdp/key.pem 2>/dev/null || true)
    if { [ "$key_link" = /etc/ssl/private/ssl-cert-snakeoil.key ] ||
         [ "$key_link" = ../ssl/private/ssl-cert-snakeoil.key ]; } &&
       awk '
           { sub(/^[[:space:]]+/, ""); sub(/[[:space:]]+$/, "") }
           tolower($0) == "[globals]" { globals=1; sections++; next }
           /^\[/ { globals=0 }
           globals && tolower($0) ~ /^key_file[[:space:]]*=/ {
               sub(/^[^=]*=[[:space:]]*/, ""); key=$0; keys++
           }
           END { exit !(sections == 1 && keys <= 1 && (key == "" || key == "/etc/xrdp/key.pem")) }
       ' /etc/xrdp/xrdp.ini && groups=$(id -nG xrdp 2>/dev/null); then
        if printf '%s\n' "$groups" | awk '{ for (i=1; i<=NF; i++) if ($i == "ssl-cert") found=1 } END { exit !found }'; then
            field host xrdp_ssl_cert_member 1
        else
            field host xrdp_ssl_cert_member 0
        fi
    fi
fi
rdp_port=3389
if [ -r /etc/xrdp/xrdp.ini ]; then
    binding=$(awk '
        { sub(/^[[:space:]]+/, ""); sub(/[[:space:]]+$/, "") }
        tolower($0) == "[globals]" { globals=1; sections++; next }
        /^\[/ { globals=0 }
        globals && tolower($0) ~ /^port[[:space:]]*=/ {
            sub(/^[^=]*=[[:space:]]*/, ""); value=$0; count++
        }
        END { if (sections == 1 && count == 1) print value }
    ' /etc/xrdp/xrdp.ini)
    case "$binding" in
        tcp://127.0.0.1:*) configured_port=${binding#tcp://127.0.0.1:}; loopback=1 ;;
        *) configured_port=$binding; loopback=0 ;;
    esac
    confirmed_loopback=0
    case "$configured_port" in
        ''|*[!0-9]*) ;;
        *) if [ "$configured_port" -gt 0 ] && [ "$configured_port" -le 65535 ]; then rdp_port=$configured_port; field rdp configured_port "$rdp_port"; if [ "$loopback" = 1 ]; then confirmed_loopback=1; fi; fi ;;
    esac
    field rdp configured_loopback "$confirmed_loopback"
fi

vnc_binary=0
for binary in Xtigervnc tigervncserver vncserver Xvnc; do
    if command -v "$binary" >/dev/null 2>&1; then vnc_binary=1; break; fi
done
vnc_version=$(printf '%s\n' "$package_rows" | awk '$1 ~ /^(tigervnc|tigervnc-standalone-server|tigervnc-server|tigervnc-server-minimal|tigervnc-x11-server|xorg-x11-Xvnc)$/ { print $2; exit }')
if [ "$vnc_binary" -eq 1 ] || [ -n "$vnc_version" ]; then
    field vnc installed 1
elif [ "$package_scan_complete" -eq 1 ]; then
    field vnc installed 0
fi
field vnc version "$vnc_version"

if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
    if loaded_units=$(systemctl list-units --all --type=service,socket --plain --no-legend --no-pager 2>/dev/null) &&
       installed_units=$(systemctl list-unit-files --type=service,socket --no-legend --no-pager 2>/dev/null); then
        vnc_units=$(printf '%s\n' "$loaded_units" | awk 'tolower($1) ~ /vnc.*\.(service|socket)$/ { print }')
        vnc_files=$(printf '%s\n' "$installed_units" | awk 'tolower($1) ~ /vnc.*\.(service|socket)$/ && $1 !~ /@\.(service|socket)$/ { print }')
        if [ -n "$vnc_units$vnc_files" ]; then
            field vnc unit_present 1
            if printf '%s\n' "$vnc_units" | awk 'NF && $3 != "inactive" && $3 != "failed" { found=1 } END { exit !found }'; then
                field vnc unit_active 1
            else
                field vnc unit_active 0
            fi
            if printf '%s\n' "$vnc_files" | awk 'NF && $2 !~ /^(disabled|static|masked|masked-runtime)$/ { found=1 } END { exit !found }'; then
                field vnc unit_enabled 1
            else
                field vnc unit_enabled 0
            fi
            if printf '%s\n' "$vnc_files" | awk '
                NF && $2 !~ /^(disabled|static|masked|masked-runtime)$/ {
                    count++; if ($1 != "tigervncserver@:1.service" || $2 !~ /^enabled$/) other=1
                }
                END { exit !(count == 1 && !other) }
            '; then
                field host vnc_only_enabled_apt_display_one 1
            fi
            failed_units=$(printf '%s\n' "$vnc_units" | awk '$3 == "failed" { print $1 }')
            if [ -n "$failed_units" ]; then
                field vnc unit_failed 1
                if command -v journalctl >/dev/null 2>&1; then
                    for unit in $failed_units; do
                        case "$unit" in *[!a-zA-Z0-9_.:@-]*) continue ;; esac
                        journalctl -u "$unit" -n 12 --no-pager 2>/dev/null | sed 's/^/# VNC log /'
                    done
                fi
            else
                field vnc unit_failed 0
            fi
        else
            field vnc unit_present 0
        fi
    fi
elif [ "$os_id" = alpine ] && [ -d /run/openrc ] && command -v rc-service >/dev/null 2>&1; then
    if rc-service -e vncserver >/dev/null 2>&1; then
        field vnc unit_present 1
        rc-service vncserver status >/dev/null 2>&1
        case "$?" in
            0) field vnc unit_active 1 ;;
            3) field vnc unit_active 0 ;;
        esac
        if runlevels=$(rc-update show 2>/dev/null); then
            if printf '%s\n' "$runlevels" | awk '$1 == "vncserver" && NF > 2 { found=1 } END { exit !found }'; then
                field vnc unit_enabled 1
            else
                field vnc unit_enabled 0
            fi
        fi
    fi
fi

if command -v pgrep >/dev/null 2>&1 && [ -d /proc ]; then
    pgrep -x xrdp >/dev/null 2>&1
    case "$?" in
        0) [ "${frontend_state:-unknown}" != active ] && field rdp manual_process 1 ;;
        1) field rdp manual_process 0 ;;
    esac
fi

vnc_ports=:
if command -v pgrep >/dev/null 2>&1 && [ -d /proc ]; then
    vnc_found=0; vnc_process_scan=1
    for binary in Xtigervnc Xvnc; do
        vnc_pids=$(pgrep -x "$binary" 2>/dev/null)
        case "$?" in 0|1) ;; *) vnc_process_scan=0; continue ;; esac
        for pid in $vnc_pids; do
            vnc_found=1
            args=$(tr '\000' ' ' < "/proc/$pid/cmdline" 2>/dev/null) || continue
            user=$(stat -c '%U' "/proc/$pid" 2>/dev/null || true)
            display_number=$(printf '%s\n' "$args" | awk '{ for (i=1; i<=NF; i++) if ($i ~ /^:[0-9]+$/) { sub(/^:/, "", $i); print $i; exit } }')
            [ -n "$display_number" ] || continue
            case "$display_number" in ''|*[!0-9]*) continue ;; esac
            [ "$display_number" -le 59535 ] || continue
            display_port=$((5900 + display_number))
            candidate=$(printf '%s\n' "$args" | awk '{ for (i=1; i<NF; i++) if ($i == "-rfbport" && $(i+1) ~ /^[0-9]+$/) { print $(i+1); exit } }')
            case "$candidate" in ''|*[!0-9]*) ;; *) display_port=$candidate ;; esac
            [ "$display_port" -gt 0 ] && [ "$display_port" -le 65535 ] || continue
            display ":$display_number" "$display_port" "$user"
            vnc_ports=$vnc_ports$display_port:
        done
    done
    if [ "$vnc_found" -eq 1 ]; then
        field vnc manual_process 1
    elif [ "$vnc_process_scan" -eq 1 ]; then
        field vnc manual_process 0
    fi
fi

# Query the SSH user's local sound server only. The xrdp login may use a different session.
preferred_audio_package=
case "$uid" in
    ''|0|*[!0-9]*) ;;
    *)
        pulse_socket="/run/user/$uid/pulse/native"
        if [ -S "$pulse_socket" ] && command -v timeout >/dev/null 2>&1 &&
            command -v pactl >/dev/null 2>&1; then
            pulse_server=$(LC_ALL=C timeout 2 pactl --server="unix:$pulse_socket" info 2>/dev/null |
                awk '/^Server Name: / { sub(/^Server Name: /, ""); print; exit }')
            case "$pulse_server" in
                'PulseAudio (on PipeWire '*) field host audio_stack PipeWire; preferred_audio_package=pipewire-module-xrdp ;;
                pulseaudio|PulseAudio) field host audio_stack PulseAudio; preferred_audio_package=pulseaudio-module-xrdp ;;
            esac
        fi
        ;;
esac
if [ "$package_manager" = apt ] && [ "$package_scan_complete" -eq 1 ]; then
    audio_package=
    audio_packages_found=0
    audio_state_unknown=0
    for module_package in pipewire-module-xrdp pulseaudio-module-xrdp; do
        module_state=$(printf '%s\n' "$package_rows" | awk -v package="$module_package" '$1 == "audio-state" && $2 == package { print $3; exit }')
        case "$module_state" in
            ''|config-files|not-installed) field host xrdp_audio_removed "$module_package" ;;
            installed)
                audio_packages_found=$((audio_packages_found + 1))
                if [ -z "$audio_package" ] || [ "$module_package" = "$preferred_audio_package" ]; then
                    audio_package=$module_package
                fi
                ;;
            *) audio_state_unknown=1 ;;
        esac
    done
    if [ "$audio_packages_found" -gt 0 ]; then
        field host xrdp_audio_installed 1
    fi
    if [ "$audio_packages_found" -eq 1 ] ||
       { [ "$audio_packages_found" -gt 1 ] && [ "$audio_package" = "$preferred_audio_package" ]; }; then
        field host xrdp_audio_package "$audio_package"
        case "$audio_package" in
            pipewire-module-xrdp) module=libpipewire-module-xrdp.so; launcher=pipewire-xrdp.desktop ;;
            pulseaudio-module-xrdp) module=module-xrdp-sink.so; launcher=pulseaudio-xrdp.desktop ;;
        esac
        files=$(dpkg-query -L "$audio_package" 2>/dev/null)
        if [ "$audio_package" = pipewire-module-xrdp ]; then
            # Debian/Ubuntu ship the module separately from the autostart launcher.
            library_files=$(dpkg-query -L libpipewire-0.3-modules-xrdp 2>/dev/null || true)
            files=$(printf "%s\n%s\n" "$files" "$library_files")
        fi
        module_path=$(printf '%s\n' "$files" | awk -F/ -v name="$module" '$NF == name && /^\// { print; exit }')
        launcher_path=$(printf '%s\n' "$files" | awk -F/ -v name="$launcher" '$NF == name && /^\// { print; exit }')
        if [ -f "$module_path" ] && [ -f "$launcher_path" ]; then
            field host xrdp_audio_files_present 1
        else
            field host xrdp_audio_files_present 0
        fi
    elif [ "$audio_packages_found" -eq 0 ] && [ "$audio_state_unknown" -eq 0 ]; then
        field host xrdp_audio_installed 0
        if [ -n "$preferred_audio_package" ] && command -v apt-cache >/dev/null 2>&1 &&
            LC_ALL=C apt-cache policy "$preferred_audio_package" 2>/dev/null |
            awk '$1 == "Candidate:" && $2 != "(none)" { found=1 } END { exit !found }'; then
            field host xrdp_audio_candidate "$preferred_audio_package"
        fi
    fi
fi
if { [ "$package_manager" = dnf ] || [ "$package_manager" = yum ]; } && [ "$package_scan_complete" -eq 1 ]; then
    audio_package=
    audio_packages_found=0
    for module_package in pipewire-module-xrdp pulseaudio-module-xrdp; do
        if printf '%s\n' "$package_rows" | awk -v package="$module_package" '$1 == package { found=1 } END { exit !found }'; then
            audio_packages_found=$((audio_packages_found + 1))
            if [ -z "$audio_package" ] || [ "$module_package" = "$preferred_audio_package" ]; then
                audio_package=$module_package
            fi
        else
            field host xrdp_audio_removed "$module_package"
        fi
    done
    if [ "$audio_packages_found" -gt 0 ]; then
        field host xrdp_audio_installed 1
        if [ "$audio_packages_found" -eq 1 ] || [ "$audio_package" = "$preferred_audio_package" ]; then
            field host xrdp_audio_package "$audio_package"
            case "$audio_package" in
                pipewire-module-xrdp) module=libpipewire-module-xrdp.so; launcher=pipewire-xrdp.desktop ;;
                pulseaudio-module-xrdp) module=module-xrdp-sink.so; launcher=pulseaudio-xrdp.desktop ;;
            esac
            files=$(rpm -ql "$audio_package" 2>/dev/null)
            module_path=$(printf '%s\n' "$files" | awk -F/ -v name="$module" '$NF == name && /^\// { print; exit }')
            launcher_path=$(printf '%s\n' "$files" | awk -F/ -v name="$launcher" '$NF == name && /^\// { print; exit }')
            if [ -n "$module_path" ] && [ -n "$launcher_path" ] && [ -f "$module_path" ] && [ -f "$launcher_path" ]; then
                field host xrdp_audio_files_present 1
            else
                field host xrdp_audio_files_present 0
            fi
        fi
    else
        field host xrdp_audio_installed 0
        if [ -n "$preferred_audio_package" ] &&
            printf '%s\n' "$rpm_rdp_available" | awk -v package="$preferred_audio_package" '$0 == package { found=1 } END { exit !found }'; then
            field host xrdp_audio_candidate "$preferred_audio_package"
        fi
    fi
fi

xfce_core=
for program in startxfce4 xfce4-session xfce4-panel xfdesktop xfwm4; do
    if command -v "$program" >/dev/null 2>&1; then
        xfce_core="${xfce_core:+$xfce_core }$program"
    fi
done
field host xfce_core_executables "$xfce_core"

# The installer provisions Xorg or Xvnc sessions.
for session in /usr/share/xsessions/*.desktop; do
    [ -f "$session" ] || continue
    session_name=${session##*/}
    field host desktop_session "${session_name%.desktop}"
done

case "${HOME:-}" in
    /*)
        if [ -n "$uid" ] && [ "$uid" != 0 ] && [ -d "$HOME" ] && [ -x "$HOME" ]; then
            if [ ! -L "$HOME/.config" ] &&
               { [ ! -e "$HOME/.config" ] || { [ -d "$HOME/.config" ] && [ -x "$HOME/.config" ]; }; }; then
                if [ -e "$HOME/.config/xfce4" ] || [ -L "$HOME/.config/xfce4" ]; then
                    field host xfce_settings_present 1
                else
                    field host xfce_settings_present 0
                fi
            fi
            if [ -e "$HOME/.xsession" ] || [ -L "$HOME/.xsession" ] ||
               [ -e "$HOME/.Xsession" ] || [ -L "$HOME/.Xsession" ] ||
               [ -e "$HOME/.xinitrc" ] || [ -L "$HOME/.xinitrc" ] ||
               [ -e "$HOME/.Xclients" ] || [ -L "$HOME/.Xclients" ]; then
                field host rdp_session_file 1
            else
                field host rdp_session_file 0
            fi
            rdp_owner_marker="$HOME/.server-launcher-rdp-session"
            rdp_session_owned=
            if [ -f "$rdp_owner_marker" ] && [ ! -L "$rdp_owner_marker" ]; then
                marker_mode=$(head -c 16 "$rdp_owner_marker" 2>/dev/null || true)
                owned_session=
                case "$marker_mode" in
                    debian) owned_session="$HOME/.xsession" ;;
                    el) owned_session="$HOME/.Xclients" ;;
                    suse) owned_session="$HOME/.xsession" ;;
                    alpine-xsession) owned_session="$HOME/.xsession" ;;
                    alpine-xinitrc) owned_session="$HOME/.xinitrc" ;;
                    *) owned_session= ;;
                esac
                if [ -n "$owned_session" ] && [ -f "$owned_session" ] && [ ! -L "$owned_session" ]; then
                    rdp_session_owned=$marker_mode
                fi
            fi
            [ -z "$rdp_session_owned" ] || field host rdp_session_owned "$rdp_session_owned"
            vnc_session_file=0
            for startup in "$HOME/.config/tigervnc/xstartup" "$HOME/.config/tigervnc/Xtigervnc-session" \
                "$HOME/.config/tigervnc/config.pl" "$HOME/.config/tigervnc/config" \
                "$HOME/.vnc/xstartup" "$HOME/.vnc/Xtigervnc-session" \
                "$HOME/.vnc/tigervnc.conf" "$HOME/.vnc/config"; do
                if [ -e "$startup" ] || [ -L "$startup" ]; then vnc_session_file=1; fi
            done
            field host vnc_session_file "$vnc_session_file"
            vnc_owner_marker="$HOME/.server-launcher-vnc-session"
            vnc_session_owned=
            if [ -f "$vnc_owner_marker" ] && [ ! -L "$vnc_owner_marker" ]; then
                marker_mode=$(head -c 16 "$vnc_owner_marker" 2>/dev/null || true)
                owned_session=
                owned_config=
                case "$marker_mode" in
                    legacy) owned_session="$HOME/.vnc/xstartup"; owned_config="$HOME/.vnc/tigervnc.conf" ;;
                    xdg) owned_session="$HOME/.config/tigervnc/xstartup"; owned_config="$HOME/.config/tigervnc/config.pl" ;;
                    fedora) owned_session="$HOME/.config/tigervnc/config"; owned_config="$owned_session" ;;
                    rpm-legacy) owned_session="$HOME/.vnc/config"; owned_config="$owned_session" ;;
                    rpm-xdg) owned_session="$HOME/.config/tigervnc/config"; owned_config="$owned_session" ;;
                    *) owned_session=; owned_config= ;;
                esac
                if [ -n "$owned_session" ] && [ -f "$owned_session" ] && [ ! -L "$owned_session" ] &&
                   [ -f "$owned_config" ] && [ ! -L "$owned_config" ]; then
                    vnc_session_owned=$marker_mode
                fi
            fi
            [ -z "$vnc_session_owned" ] || field host vnc_session_owned "$vnc_session_owned"
            for mode in xdg legacy; do
                case "$mode" in
                    xdg) startup="$HOME/.config/tigervnc/xstartup" ;;
                    legacy) startup="$HOME/.vnc/xstartup" ;;
                esac
                if [ -f "$startup" ] && [ -x "$startup" ] && [ ! -L "$startup" ]; then
                    field host "vnc_xstartup_$mode" 1
                fi
            done
        fi
        ;;
esac

vnc_managed_profile=0
vnc_password_path=
vnc_user_config=
vnc_xdg_profile=0
vnc_allow_bare_localhost=0
case "$os_id:$os_version:$package_manager" in
    debian:12:apt|ubuntu:22.04:apt|ubuntu:24.04:apt)
        vnc_managed_profile=1
        vnc_password_path=${HOME:-}/.vnc/passwd
        vnc_user_config=${HOME:-}/.vnc/tigervnc.conf
        ;;
    debian:13:apt|ubuntu:26.04:apt)
        vnc_managed_profile=1
        vnc_xdg_profile=1
        vnc_password_path=${HOME:-}/.config/tigervnc/passwd
        vnc_user_config=${HOME:-}/.config/tigervnc/config.pl
        ;;
    fedora:44:dnf|fedora:45:dnf)
        vnc_managed_profile=1
        vnc_xdg_profile=1
        vnc_allow_bare_localhost=1
        vnc_password_path=${HOME:-}/.config/tigervnc/passwd
        vnc_user_config=${HOME:-}/.config/tigervnc/config
        ;;
    arch:*:pacman)
        vnc_version_major=${vnc_version%%.*}
        vnc_version_rest=${vnc_version#*.}
        vnc_version_minor=${vnc_version_rest%%.*}
        case "$vnc_version_major:$vnc_version_minor" in
            *[!0-9:]*|:*|*:) ;;
            *)
                if [ "$vnc_version_major" -gt 1 ] ||
                   { [ "$vnc_version_major" -eq 1 ] && [ "$vnc_version_minor" -ge 14 ]; }; then
                    vnc_managed_profile=1
                    vnc_xdg_profile=1
                    vnc_allow_bare_localhost=1
                    vnc_password_path=${HOME:-}/.config/tigervnc/passwd
                    vnc_user_config=${HOME:-}/.config/tigervnc/config
                fi
                ;;
        esac
        ;;
    alpine:3.24:apk)
        vnc_version_major=${vnc_version%%.*}
        vnc_version_rest=${vnc_version#*.}
        vnc_version_minor=${vnc_version_rest%%.*}
        case "$vnc_version_major:$vnc_version_minor" in
            *[!0-9:]*|:*|*:) ;;
            *)
                if [ "$vnc_version_major" -gt 1 ] ||
                   { [ "$vnc_version_major" -eq 1 ] && [ "$vnc_version_minor" -ge 16 ]; }; then
                    vnc_managed_profile=1
                    vnc_xdg_profile=1
                    vnc_allow_bare_localhost=1
                    vnc_password_path=${HOME:-}/.config/tigervnc/passwd
                    vnc_user_config=${HOME:-}/.config/tigervnc/config
                fi
                ;;
        esac
        ;;
    almalinux:8:dnf|almalinux:9:dnf|rocky:8:dnf|rocky:9:dnf|centos:9:dnf|ol:8:dnf|ol:9:dnf|almalinux:8:yum|almalinux:9:yum|rocky:8:yum|rocky:9:yum|centos:9:yum|ol:8:yum|ol:9:yum)
        vnc_version_major=${vnc_version%%.*}
        vnc_version_minor=${vnc_version#*.}
        vnc_version_minor=${vnc_version_minor%%.*}
        case "$vnc_version_major:$vnc_version_minor" in
            *[!0-9:]*|:*|*:) ;;
            *)
                vnc_managed_profile=1
                vnc_allow_bare_localhost=1
                if [ "$vnc_version_major" -gt 1 ] ||
                   { [ "$vnc_version_major" -eq 1 ] && [ "$vnc_version_minor" -ge 14 ]; }; then
                    vnc_xdg_profile=1
                    vnc_password_path=${HOME:-}/.config/tigervnc/passwd
                    vnc_user_config=${HOME:-}/.config/tigervnc/config
                else
                    vnc_password_path=${HOME:-}/.vnc/passwd
                    vnc_user_config=${HOME:-}/.vnc/config
                fi
                ;;
        esac
        ;;
esac
if [ "$vnc_managed_profile" -eq 1 ] && [ -n "$vnc_user_config" ] &&
   [ -f "$vnc_user_config" ] && [ ! -L "$vnc_user_config" ] &&
   printf '%s\n' 'session=xfce' 'localhost' | cmp -s - "$vnc_user_config"; then
    field host vnc_managed_session_config 1
fi
vnc_home_valid=0
case "${HOME:-}" in
    /*) if [ -d "$HOME" ] && [ -x "$HOME" ] && [ ! -L "$HOME" ]; then vnc_home_valid=1; fi ;;
esac
if [ "$vnc_managed_profile" -eq 1 ] && [ "$vnc_home_valid" -eq 1 ] &&
   [ -n "$uid" ] && [ "$uid" != 0 ] && [ -n "$vnc_password_path" ]; then
    vnc_password_status=missing
    vnc_password_parent=${vnc_password_path%/*}
    vnc_password_parent_parent=${vnc_password_parent%/*}
    if [ -L "${HOME:-}" ] || [ -L "$vnc_password_parent_parent" ] || [ -L "$vnc_password_parent" ] || [ -L "$vnc_password_path" ]; then
        vnc_password_status=unsafe
    elif [ -e "$vnc_password_path" ]; then
        vnc_password_status=unsafe
        if [ -f "$vnc_password_path" ] && [ -r "$vnc_password_path" ] &&
           metadata=$(stat -c '%u %a %s' "$vnc_password_path" 2>/dev/null); then
            file_owner=${metadata%% *}
            metadata=${metadata#* }
            file_mode=${metadata%% *}
            file_size=${metadata#* }
            case "$file_size" in
                ''|*[!0-9]*) ;;
                *)
                    if [ "$file_owner" = "$uid" ] && [ "$file_size" -gt 0 ]; then
                        case "$file_mode" in 400|600) vnc_password_status=ready ;; esac
                    fi
                    ;;
            esac
            case "$file_owner:$file_mode" in *[!0-9:]*) vnc_password_status=unsafe ;; esac
        fi
    fi
    field host vnc_password_file_status "$vnc_password_status"
fi

read_vnc_localhost() {
    awk -v allow_bare="${2:-0}" '
        {
            line=$0
            sub(/^[[:space:]]*/, "", line)
            sub(/[[:space:]]*#.*/, "", line)
            normalized=tolower(line)
            if (normalized ~ /^\$?localhost([[:space:]]*=|$)/) {
                if (normalized !~ /=/) {
                    if (allow_bare) state="yes"
                    else invalid=1
                    next
                }
                sub(/^[^=]*=[[:space:]]*/, "", line)
                gsub(/[\";[:space:]]/, "", line)
                value=tolower(line)
                if (value == "yes" || value == "true" || value == "1") state="yes"
                else if (value == "no" || value == "false" || value == "0") state="no"
                else invalid=1
            } else if (normalized ~ /^\$?localhost([[:space:]]|=)/ || index(normalized, "$localhost") > 0) invalid=1
        }
        END {
            if (invalid) print "invalid"
            else if (state != "") print state
            else print "unset"
        }
    ' "$1" 2>/dev/null
}

if [ "$vnc_managed_profile" -eq 1 ] && [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
    vnc_template=tigervncserver@
    vnc_unit=tigervncserver@:1.service
    vnc_template_path_a=/lib/systemd/system/tigervncserver@.service
    vnc_template_path_b=/usr/lib/systemd/system/tigervncserver@.service
    if ! { [ "$os_id" = debian ] || [ "$os_id" = ubuntu ]; }; then
        vnc_template=vncserver@
        vnc_unit=vncserver@:1.service
        vnc_template_path_a=/lib/systemd/system/vncserver@.service
        vnc_template_path_b=/usr/lib/systemd/system/vncserver@.service
    fi
    template_available=
    for template in "$vnc_template_path_a" "$vnc_template_path_b"; do
        if [ -f "$template" ]; then template_available=1; break; fi
    done
    if [ -n "$template_available" ]; then
        field host vnc_display_one_template_available 1
    elif [ "$package_scan_complete" -eq 1 ]; then
        field host vnc_display_one_template_available 0
    fi

    instance_info=
    if instance=$(systemctl show -p LoadState -p ActiveState -p FragmentPath -p DropInPaths "$vnc_unit" 2>/dev/null); then
        instance_info=$instance
        instance_load=$(printf '%s\n' "$instance" | sed -n 's/^LoadState=//p')
        instance_active=$(printf '%s\n' "$instance" | sed -n 's/^ActiveState=//p')
        case "$instance_load" in
            loaded) field host vnc_display_one_unit_present 1 ;;
            not-found) field host vnc_display_one_unit_present 0 ;;
        esac
        case "$instance_active" in
            active) field host vnc_display_one_unit_active 1 ;;
            inactive|failed) field host vnc_display_one_unit_active 0 ;;
        esac
    fi

    template_info=
    if template=$(systemctl show -p LoadState -p FragmentPath -p DropInPaths "$vnc_template.service" 2>/dev/null); then
        template_info=$template
    fi

    mapping_file=/etc/tigervnc/vncserver.users
    if [ -L "$mapping_file" ]; then
        field host vnc_display_one_mapping invalid
    elif [ ! -e "$mapping_file" ]; then
        field host vnc_display_one_mapping missing
    elif [ -f "$mapping_file" ] && [ -r "$mapping_file" ] && [ -n "$ssh_user" ]; then
        if mapping=$(awk -v ssh_user="$ssh_user" '
            /^[[:space:]]*($|#)/ { next }
            {
                line=$0
                if (line !~ /^[[:space:]]*:[0-9]+[[:space:]]*=[[:space:]]*[a-zA-Z0-9_][a-zA-Z0-9_.-]*[[:space:]]*$/) {
                    invalid=1
                    next
                }
                display=line
                sub(/^[[:space:]]*/, "", display)
                sub(/[[:space:]]*=.*/, "", display)
                sub(/[[:space:]]*$/, "", display)
                owner=line
                sub(/^[^=]*=[[:space:]]*/, "", owner)
                sub(/[[:space:]]*$/, "", owner)
                if (seen[display]++) duplicate=1
                if (display == ":1") { display_owner=owner; count++ }
            }
            END {
                if (invalid) print "invalid"
                else if (duplicate || count > 1) print "ambiguous"
                else if (count == 0) print "unassigned"
                else if (display_owner == ssh_user) print "ssh-user"
                else print "other-user"
            }
        ' "$mapping_file" 2>/dev/null); then
            field host vnc_display_one_mapping "$mapping"
        fi
    else
        field host vnc_display_one_mapping invalid
    fi

    vnc_effective_localhost=unset
    vnc_localhost_unknown=0
    for config in /etc/tigervnc/vncserver-config-defaults; do
        if [ -L "$config" ]; then
            vnc_localhost_unknown=1
        elif [ -e "$config" ]; then
            if [ -f "$config" ] && [ -r "$config" ]; then
                setting=$(read_vnc_localhost "$config")
                case "$setting" in
                    yes|no) vnc_effective_localhost=$setting ;;
                    unset) ;;
                    *) vnc_localhost_unknown=1 ;;
                esac
            else
                vnc_localhost_unknown=1
            fi
        fi
    done
    if [ "$vnc_home_valid" -eq 1 ]; then
        if [ -L "$vnc_user_config" ]; then
            vnc_localhost_unknown=1
        elif [ -e "$vnc_user_config" ]; then
            if [ -f "$vnc_user_config" ] && [ -r "$vnc_user_config" ]; then
                setting=$(read_vnc_localhost "$vnc_user_config" "$vnc_allow_bare_localhost")
                case "$setting" in
                    yes|no) vnc_effective_localhost=$setting ;;
                    unset) ;;
                    *) vnc_localhost_unknown=1 ;;
                esac
            else
                vnc_localhost_unknown=1
            fi
        elif [ "$vnc_xdg_profile" -eq 0 ] && [ -L "${HOME:-}/.vnc/config" ]; then
            vnc_localhost_unknown=1
        elif [ "$vnc_xdg_profile" -eq 0 ] && [ -f "${HOME:-}/.vnc/config" ] && [ -r "${HOME:-}/.vnc/config" ]; then
            setting=$(read_vnc_localhost "${HOME:-}/.vnc/config" 1)
            case "$setting" in
                yes|no) vnc_effective_localhost=$setting ;;
                unset) ;;
                *) vnc_localhost_unknown=1 ;;
            esac
        elif [ "$vnc_xdg_profile" -eq 1 ] && [ -L "${HOME:-}/.config/tigervnc/config" ]; then
            vnc_localhost_unknown=1
        elif [ "$vnc_xdg_profile" -eq 1 ] && [ -e "${HOME:-}/.config/tigervnc/config" ]; then
            if [ -f "${HOME:-}/.config/tigervnc/config" ] && [ -r "${HOME:-}/.config/tigervnc/config" ]; then
                setting=$(read_vnc_localhost "${HOME:-}/.config/tigervnc/config" 1)
                case "$setting" in
                    yes|no) vnc_effective_localhost=$setting ;;
                    unset) ;;
                    *) vnc_localhost_unknown=1 ;;
                esac
            else
                vnc_localhost_unknown=1
            fi
        fi
    else
        vnc_localhost_unknown=1
    fi
    config=/etc/tigervnc/vncserver-config-mandatory
    if [ -L "$config" ]; then
        vnc_localhost_unknown=1
    elif [ -e "$config" ]; then
        if [ -f "$config" ] && [ -r "$config" ]; then
            setting=$(read_vnc_localhost "$config")
            case "$setting" in
                yes|no) vnc_effective_localhost=$setting ;;
                unset) ;;
                *) vnc_localhost_unknown=1 ;;
            esac
        else
            vnc_localhost_unknown=1
        fi
    fi
    for unit_info in "$template_info" "$instance_info"; do
        if [ -z "$unit_info" ]; then
            vnc_localhost_unknown=1
            continue
        fi
        dropins_count=$(printf '%s\n' "$unit_info" | awk -F= '$1 == "DropInPaths" { count++ } END { print count+0 }')
        fragment_count=$(printf '%s\n' "$unit_info" | awk -F= '$1 == "FragmentPath" { count++ } END { print count+0 }')
        dropins=$(printf '%s\n' "$unit_info" | sed -n 's/^DropInPaths=//p')
        fragment=$(printf '%s\n' "$unit_info" | sed -n 's/^FragmentPath=//p')
        if [ "$dropins_count" -ne 1 ] || [ "$fragment_count" -ne 1 ] || [ -n "$dropins" ] ||
           { [ -n "$fragment" ] && [ "$fragment" != "$vnc_template_path_a" ] &&
             [ "$fragment" != "$vnc_template_path_b" ]; } ||
           [ -z "$fragment" ]; then
            vnc_localhost_unknown=1
        else
            unit_localhost=$(awk '
                /^[[:space:]]*ExecStart=/ {
                    count++
                    line=tolower($0)
                    for (i=1; i<=NF; i++) {
                        token=$i
                        if (token == "-localhost" || token == "--localhost") {
                            value=tolower($(i+1))
                            if (value == "yes" || value == "true" || value == "1") state="yes"
                            else if (value == "no" || value == "false" || value == "0") state="no"
                            else invalid=1
                        } else if (token ~ /^--?localhost=/) {
                            sub(/^--?localhost=/, "", token)
                            if (token == "yes" || token == "true" || token == "1") state="yes"
                            else if (token == "no" || token == "false" || token == "0") state="no"
                            else invalid=1
                        }
                    }
                }
                END { if (invalid || count != 1) print "invalid"; else if (state != "") print state; else print "unset" }
            ' "$fragment" 2>/dev/null)
            case "$unit_localhost" in
                yes|no) vnc_effective_localhost=$unit_localhost ;;
                unset) ;;
                *) vnc_localhost_unknown=1 ;;
            esac
        fi
    done
    if [ "$vnc_localhost_unknown" -eq 1 ]; then
        field host vnc_localhost_config unknown
    else
        case "$vnc_effective_localhost" in
            yes) field host vnc_localhost_config confirmed ;;
            no) field host vnc_localhost_config not-confirmed ;;
            *) field host vnc_localhost_config unknown ;;
        esac
    fi
elif [ "$vnc_managed_profile" -eq 1 ] && [ "$os_id" = alpine ] &&
     [ "$os_version" = 3.24 ] && [ "$package_manager" = apk ]; then
    mapping_file=/etc/conf.d/vncserver
    if [ -L "$mapping_file" ]; then
        field host vnc_display_one_mapping invalid
    elif [ ! -e "$mapping_file" ]; then
        field host vnc_display_one_mapping missing
    elif [ -f "$mapping_file" ] && [ -r "$mapping_file" ] && command -v stat >/dev/null 2>&1; then
        metadata=$(stat -c '%u %a' "$mapping_file" 2>/dev/null || true)
        case "$metadata" in
            "0 400"|"0 440"|"0 444"|"0 600"|"0 640"|"0 644")
                if mapping=$(awk -v ssh_user="$ssh_user" -v ssh_group="$(id -gn "$ssh_user" 2>/dev/null || true)" '
                    /^[[:space:]]*($|#)/ { next }
                    {
                        if ($0 !~ /^[[:space:]]*(VNC_DISPLAY|VNC_USER|VNC_GROUP)="?[a-zA-Z0-9_.:-]+"?[[:space:]]*$/) { invalid=1; next }
                        key=$0
                        sub(/=.*/, "", key)
                        gsub(/^[[:space:]]+|[[:space:]]+$/, "", key)
                        value=$0
                        sub(/^[^=]*=[[:space:]]*/, "", value)
                        gsub(/^"|"$/, "", value)
                        if (key in values) { invalid=1; next }
                        values[key]=value
                        count++
                    }
                    END {
                        if (invalid || count != 3 || values["VNC_DISPLAY"] != ":1" || values["VNC_USER"] !~ /^[a-zA-Z_][a-zA-Z0-9_.-]*$/ || values["VNC_GROUP"] !~ /^[a-zA-Z_][a-zA-Z0-9_.-]*$/) print "invalid"
                        else if (values["VNC_USER"] == "root") print "other-user"
                        else if (values["VNC_USER"] == ssh_user && values["VNC_GROUP"] == ssh_group) print "ssh-user"
                        else print "other-user"
                    }
                ' "$mapping_file" 2>/dev/null); then
                    field host vnc_display_one_mapping "$mapping"
                else
                    field host vnc_display_one_mapping invalid
                fi
                ;;
            *) field host vnc_display_one_mapping invalid ;;
        esac
    else
        field host vnc_display_one_mapping invalid
    fi

    init_script=/etc/init.d/vncserver
    if [ -f "$init_script" ] && [ ! -L "$init_script" ] && command -v sha512sum >/dev/null 2>&1; then
        init_digest=$(sha512sum "$init_script" 2>/dev/null | awk 'NR == 1 {print $1}')
        if [ "$init_digest" = a81962b8019e59fd667fb344989c5c38725e803bad43b2fdd977c29bd0b7d32dca1797cf0b6af5ba9071b0a1d7c9628a28b3fafd374ef8241e7e2401406401dc ]; then
            field host vnc_display_one_template_available 1
        else
            field host vnc_display_one_template_available 0
        fi
    fi

    vnc_effective_localhost=unset
    vnc_localhost_unknown=0
    for config in /etc/tigervnc/vncserver-config-defaults; do
        if [ -L "$config" ]; then
            vnc_localhost_unknown=1
        elif [ -e "$config" ]; then
            if [ -f "$config" ] && [ -r "$config" ]; then
                setting=$(read_vnc_localhost "$config")
                case "$setting" in
                    yes|no) vnc_effective_localhost=$setting ;;
                    unset) ;;
                    *) vnc_localhost_unknown=1 ;;
                esac
            else
                vnc_localhost_unknown=1
            fi
        fi
    done
    if [ "${mapping:-}" = ssh-user ] && [ "$vnc_home_valid" -eq 1 ] && [ -f "$vnc_user_config" ] && [ -r "$vnc_user_config" ] && [ ! -L "$vnc_user_config" ]; then
        setting=$(read_vnc_localhost "$vnc_user_config" "$vnc_allow_bare_localhost")
        case "$setting" in
            yes|no) vnc_effective_localhost=$setting ;;
            unset) ;;
            *) vnc_localhost_unknown=1 ;;
        esac
    else
        vnc_localhost_unknown=1
    fi
    config=/etc/tigervnc/vncserver-config-mandatory
    if [ -L "$config" ]; then
        vnc_localhost_unknown=1
    elif [ -e "$config" ]; then
        if [ -f "$config" ] && [ -r "$config" ]; then
            setting=$(read_vnc_localhost "$config")
            case "$setting" in
                yes|no) vnc_effective_localhost=$setting ;;
                unset) ;;
                *) vnc_localhost_unknown=1 ;;
            esac
        else
            vnc_localhost_unknown=1
        fi
    fi
    if [ "$vnc_localhost_unknown" -eq 1 ]; then
        field host vnc_localhost_config unknown
    else
        case "$vnc_effective_localhost" in
            yes) field host vnc_localhost_config confirmed ;;
            no) field host vnc_localhost_config not-confirmed ;;
            *) field host vnc_localhost_config unknown ;;
        esac
    fi
fi

if command -v ufw >/dev/null 2>&1; then
    if [ "$passwordless_sudo" -eq 1 ]; then
        ufw_hint=$(sudo -n ufw status 2>&1 | sed -n '1p')
    else
        ufw_hint=$(ufw status 2>&1 | sed -n '1p')
    fi
    field host firewall_hint "ufw: $ufw_hint"
fi
if command -v firewall-cmd >/dev/null 2>&1; then
    field host firewall_hint "firewalld: $(firewall-cmd --state 2>&1 | sed -n '1p')"
fi

if [ -r /proc/meminfo ]; then
    awk '
        /^MemAvailable:/ && $2 ~ /^[0-9]+$/ { print "SLD/1\tfield\thost\tavailable_memory_mb\t" int($2 / 1024) }
        /^MemTotal:/ && $2 ~ /^[0-9]+$/ { print "SLD/1\tfield\thost\ttotal_memory_mb\t" int($2 / 1024) }
    ' /proc/meminfo
fi
df -Pm "${HOME:-/}" 2>/dev/null | awk 'NR == 2 {
    if ($4 ~ /^[0-9]+$/) print "SLD/1\tfield\thost\tfree_disk_mb\t" $4
    if ($2 ~ /^[0-9]+$/) print "SLD/1\tfield\thost\ttotal_disk_mb\t" $2
}'

listener_source=
if command -v ss >/dev/null 2>&1 && listener_rows=$(ss -H -ltnp 2>/dev/null); then
    listener_source=ss
elif command -v netstat >/dev/null 2>&1 && listener_rows=$(netstat -ltnp 2>/dev/null); then
    listener_source=netstat
fi
if [ -n "$listener_source" ]; then
    printf '%s\n' "$listener_rows" | awk -v source="$listener_source" -v rdp_port="$rdp_port" \
        -v profile_rdp_port="$profile_rdp_port" -v profile_vnc_port="$profile_vnc_port" -v vnc_ports="$vnc_ports" '
        source == "ss" && $1 != "LISTEN" { next }
        source == "netstat" && ($1 !~ /^tcp/ || $6 != "LISTEN") { next }
        {
            endpoint = $4
            count = split(endpoint, parts, ":")
            port = parts[count] + 0
            if (port < 1 || port > 65535) next
            rdp = port == rdp_port || port == profile_rdp_port
            vnc = port == profile_vnc_port || index(vnc_ports, ":" port ":") || (!rdp && port >= 5900 && port <= 5910)
            address = substr(endpoint, 1, length(endpoint) - length(parts[count]) - 1)
            process = "-"; pid = "-"
            if (source == "ss") {
                for (i = 1; i <= NF; i++) if ($i ~ /users:\(\(/) {
                    process = $i
                    sub(/^.*users:\(\("/, "", process)
                    sub(/".*$/, "", process)
                    if ($i ~ /pid=[0-9]+/) { pid = $i; sub(/^.*pid=/, "", pid); sub(/[^0-9].*$/, "", pid) }
                }
            } else if ($7 != "-" && index($7, "/") > 0) {
                split($7, owner_parts, "/")
                pid = owner_parts[1]
                process = owner_parts[2]
            }
            if (process == "xrdp") rdp = 1
            if (process == "Xtigervnc" || process == "Xvnc") vnc = 1
            gsub(/%/, "%25", address)
            gsub(/%/, "%25", process)
            if (rdp) printf "SLD/1\tlistener\trdp\t%s\t%d\t%s\t%s\t-\n", address, port, process, pid
            if (vnc) printf "SLD/1\tlistener\tvnc\t%s\t%d\t%s\t%s\t-\n", address, port, process, pid
        }
    ' && listener_scan_complete=1
else
    awk -v rdp_port="$rdp_port" -v profile_rdp_port="$profile_rdp_port" \
        -v profile_vnc_port="$profile_vnc_port" -v vnc_ports="$vnc_ports" '
        function hexbyte(value, i, digit, number) {
            value = toupper(value); number = 0
            for (i = 1; i <= length(value); i++) {
                digit = index("0123456789ABCDEF", substr(value, i, 1)) - 1
                if (digit < 0) return 0
                number = number * 16 + digit
            }
            return number
        }
        FNR > 1 && $4 == "0A" {
            split($2, endpoint, ":")
            port = hexbyte(endpoint[2])
            if (port < 1 || port > 65535) next
            rdp = port == rdp_port || port == profile_rdp_port
            vnc = port == profile_vnc_port || index(vnc_ports, ":" port ":") || (!rdp && port >= 5900 && port <= 5910)
            if (FILENAME ~ /tcp6$/) {
                address = endpoint[1] ~ /^0+$/ ? "::" : "unknown"
            } else {
                hex = endpoint[1]
                address = sprintf("%d.%d.%d.%d", hexbyte(substr(hex, 7, 2)), hexbyte(substr(hex, 5, 2)), hexbyte(substr(hex, 3, 2)), hexbyte(substr(hex, 1, 2)))
            }
            if (rdp) printf "SLD/1\tlistener\trdp\t%s\t%d\t-\t-\t-\n", address, port
            if (vnc) printf "SLD/1\tlistener\tvnc\t%s\t%d\t-\t-\t-\n", address, port
        }
    ' /proc/net/tcp /proc/net/tcp6 2>/dev/null && listener_scan_complete=1
fi
if [ "${listener_scan_complete:-0}" = 1 ]; then
    field rdp listener_scan_complete 1
    field vnc listener_scan_complete 1
fi
printf 'SLD/1\tend\n'
