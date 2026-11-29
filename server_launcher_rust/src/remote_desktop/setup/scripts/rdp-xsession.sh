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
    fedora)
        grep -Fq '/etc/X11/xinit/Xsession' /etc/xrdp/startwm.sh &&
            grep -Fq '$HOME/.Xclients' /etc/X11/xinit/Xsession ||
            { echo 'Installed xrdp/Xsession does not confirm ~/.Xclients handoff.' >&2; exit 1; }
        target="$HOME/.Xclients"
        ;;
    *) echo 'Unsupported XRDP session template.' >&2; exit 1 ;;
esac
for existing in "$HOME/.xsession" "$HOME/.Xsession" "$HOME/.Xclients"; do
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
