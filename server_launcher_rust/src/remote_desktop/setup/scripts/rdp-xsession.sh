set -eu
[ "$(id -u)" -ne 0 ] || { echo 'Use the regular desktop account.' >&2; exit 1; }
case "${HOME:-}" in
    /*) ;;
    *) echo 'The desktop account has no absolute home directory.' >&2; exit 1 ;;
esac
command -v xfce4-session >/dev/null || { echo 'XFCE is not available for this account.' >&2; exit 1; }
mode=${1:-debian}
case "$mode" in
    debian)
        grep -q '/etc/X11/Xsession' /etc/xrdp/startwm.sh &&
            grep -qx 'allow-user-xsession' /etc/X11/Xsession.options ||
            { echo 'Review how the installed xrdp startup script uses Xsession.' >&2; exit 1; }
        target="$HOME/.xsession"
        ;;
    el)
        grep -Fq '/etc/X11/xinit/Xsession' /etc/xrdp/startwm.sh &&
            grep -Fq '$HOME/.Xclients' /etc/X11/xinit/Xsession ||
            { echo 'Installed xrdp/Xsession does not confirm ~/.Xclients handoff.' >&2; exit 1; }
        target="$HOME/.Xclients"
        ;;
    suse)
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
        target="$HOME/.xsession"
        ;;
    alpine)
        awk '$0 !~ /^[[:space:]]*#/ && index($0, "/etc/X11/xinit/xinitrc") { found=1 } END { exit !found }' /etc/xrdp/startwm.sh ||
            { echo 'Installed xrdp startup script does not confirm the Alpine xinitrc path.' >&2; exit 1; }
        if awk '$0 !~ /^[[:space:]]*#/ && (index($0, "$HOME/.xsession") || index($0, "~/.xsession")) { found=1 } END { exit !found }' /etc/X11/xinit/xinitrc; then
            target="$HOME/.xsession"
        elif awk '$0 !~ /^[[:space:]]*#/ && (index($0, "$HOME/.xinitrc") || index($0, "~/.xinitrc")) { found=1 } END { exit !found }' /etc/X11/xinit/xinitrc; then
            target="$HOME/.xinitrc"
        else
            echo 'Installed Alpine xinitrc does not confirm a supported per-user session file.' >&2
            exit 1
        fi
        ;;
    *) echo 'Unsupported XRDP session template.' >&2; exit 1 ;;
esac
for existing in "$HOME/.xsession" "$HOME/.Xsession" "$HOME/.Xclients" "$HOME/.xinitrc"; do
    if [ -e "$existing" ] || [ -L "$existing" ]; then
        echo 'An existing X session file needs manual review.' >&2
        exit 1
    fi
done
umask 077
temp=$(mktemp "$HOME/.server-launcher-xsession.XXXXXX")
trap 'rm -f -- "$temp"' EXIT
printf '%s\n' '#!/bin/sh' 'exec xfce4-session' > "$temp"
chmod 700 "$temp"
ln -T -- "$temp" "$target"
printf 'Created %s. Verify XFCE by signing in through the RDP tunnel.\n' "$target"
