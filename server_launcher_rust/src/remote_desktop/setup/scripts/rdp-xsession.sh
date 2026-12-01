set -eu
[ "$(id -u)" -ne 0 ] || { echo 'Use the regular desktop account.' >&2; exit 1; }
case "${HOME:-}" in
    /*) ;;
    *) echo 'The desktop account has no absolute home directory.' >&2; exit 1 ;;
esac
action=install
if [ "${1:-}" = remove ]; then
    action=remove
    mode=${2:-}
else
    mode=${1:-debian}
fi
if [ "$action" = install ]; then
    command -v xfce4-session >/dev/null || { echo 'XFCE is not available for this account.' >&2; exit 1; }
fi
case "$mode" in
    debian)
        if [ "$action" = install ]; then
            grep -q '/etc/X11/Xsession' /etc/xrdp/startwm.sh &&
                grep -qx 'allow-user-xsession' /etc/X11/Xsession.options ||
                { echo 'Review how the installed xrdp startup script uses Xsession.' >&2; exit 1; }
        fi
        target="$HOME/.xsession"
        ;;
    el)
        if [ "$action" = install ]; then
            grep -Fq '/etc/X11/xinit/Xsession' /etc/xrdp/startwm.sh &&
                grep -Fq '$HOME/.Xclients' /etc/X11/xinit/Xsession ||
                { echo 'Installed xrdp/Xsession does not confirm ~/.Xclients handoff.' >&2; exit 1; }
        fi
        target="$HOME/.Xclients"
        ;;
    suse)
        if [ "$action" = install ]; then
            awk '$0 !~ /^[[:space:]]*#/ && index($0, ". /etc/X11/xdm/Xsession") { found=1 } END { exit !found }' /etc/xrdp/startwm.sh ||
                awk '$0 !~ /^[[:space:]]*#/ && index($0, ". /usr/etc/X11/xdm/Xsession") { found=1 } END { exit !found }' /etc/xrdp/startwm.sh ||
                { echo 'Installed xrdp startup script does not confirm the openSUSE Xsession path.' >&2; exit 1; }
            handler=
            for candidate in /etc/X11/xdm/Xsession /usr/etc/X11/xdm/Xsession; do
                if [ -r "$candidate" ] && awk '$0 !~ /^[[:space:]]*#/ && index($0, "$HOME/.xsession") { found=1 } END { exit !found }' "$candidate"; then
                    handler=$candidate
                    break
                fi
            done
            [ -n "$handler" ] || { echo 'Installed Xsession does not confirm ~/.xsession handoff.' >&2; exit 1; }
        fi
        target="$HOME/.xsession"
        ;;
    alpine)
        if [ "$action" = install ]; then
            awk '$0 !~ /^[[:space:]]*#/ && index($0, "/etc/X11/xinit/xinitrc") { found=1 } END { exit !found }' /etc/xrdp/startwm.sh ||
                { echo 'Installed xrdp startup script does not confirm the Alpine xinitrc path.' >&2; exit 1; }
            if awk '$0 !~ /^[[:space:]]*#/ && (index($0, "$HOME/.xsession") || index($0, "~/.xsession")) { found=1 } END { exit !found }' /etc/X11/xinit/xinitrc; then
                target="$HOME/.xsession"
                marker_value=alpine-xsession
            elif awk '$0 !~ /^[[:space:]]*#/ && (index($0, "$HOME/.xinitrc") || index($0, "~/.xinitrc")) { found=1 } END { exit !found }' /etc/X11/xinit/xinitrc; then
                target="$HOME/.xinitrc"
                marker_value=alpine-xinitrc
            else
                echo 'Installed Alpine xinitrc does not confirm a supported per-user session file.' >&2
                exit 1
            fi
        else
            target="$HOME/.xsession"
            marker_value=alpine-xsession
        fi
        ;;
    *) echo 'Unsupported XRDP session template.' >&2; exit 1 ;;
esac
marker="$HOME/.server-launcher-rdp-session"
if [ "$action" = remove ]; then
    marker_mode=$(head -c 16 "$marker" 2>/dev/null || true)
    if [ "$mode" = alpine ]; then
        case "$marker_mode" in
            alpine-xsession) target="$HOME/.xsession" ;;
            alpine-xinitrc) target="$HOME/.xinitrc" ;;
            *) target= ;;
        esac
    elif [ "$marker_mode" != "$mode" ]; then
        target=
    fi
    [ -f "$marker" ] && [ ! -L "$marker" ] && [ -n "$target" ] ||
        { echo 'No matching Server Launcher ownership marker was found.' >&2; exit 1; }
    [ -f "$target" ] && [ ! -L "$target" ] ||
        { echo 'The recorded session file is missing or is no longer a regular file.' >&2; exit 1; }
    expected=$(mktemp "$HOME/.server-launcher-remove.XXXXXX")
    trap 'rm -f -- "$expected"' EXIT
    printf '%s\n' '#!/bin/sh' 'exec xfce4-session' > "$expected"
    cmp -s "$expected" "$target" ||
        { echo 'The session file changed after Server Launcher created it; leaving it untouched.' >&2; exit 1; }
    rm -- "$target" "$marker"
    printf 'Removed unchanged Server Launcher session file %s.\n' "$target"
    exit 0
fi
for existing in "$HOME/.xsession" "$HOME/.Xsession" "$HOME/.Xclients" "$HOME/.xinitrc"; do
    if [ -e "$existing" ] || [ -L "$existing" ]; then
        echo 'An existing X session file needs manual review.' >&2
        exit 1
    fi
done
[ ! -e "$marker" ] && [ ! -L "$marker" ] ||
    { echo 'A Server Launcher session marker already exists and needs manual review.' >&2; exit 1; }
umask 077
temp=$(mktemp "$HOME/.server-launcher-xsession.XXXXXX")
marker_temp=
created_target=0
marker_created=0
cleanup() {
    if [ "$created_target" = 1 ] && [ "$marker_created" != 1 ] &&
       [ -e "$target" ] && [ ! -L "$target" ] && [ "$temp" -ef "$target" ]; then
        rm -f -- "$target"
    fi
    [ -z "$marker_temp" ] || rm -f -- "$marker_temp"
    rm -f -- "$temp"
}
trap cleanup EXIT
printf '%s\n' '#!/bin/sh' 'exec xfce4-session' > "$temp"
chmod 700 "$temp"
ln -T -- "$temp" "$target"
created_target=1
marker_temp=$(mktemp "$HOME/.server-launcher-rdp-marker.XXXXXX")
printf '%s\n' "${marker_value:-$mode}" > "$marker_temp"
chmod 600 "$marker_temp"
ln -T -- "$marker_temp" "$marker"
marker_created=1
created_target=0
printf 'Created %s and recorded ownership. Verify XFCE by signing in through the RDP tunnel.\n' "$target"
