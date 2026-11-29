set -eu
[ "$(id -u)" -ne 0 ] || { echo 'Use the regular desktop account.' >&2; exit 1; }
case "${HOME:-}" in
    /*) ;;
    *) echo 'The desktop account has no absolute home directory.' >&2; exit 1 ;;
esac
case "$1" in
    fedora) command -v vncserver >/dev/null ;;
    *) command -v tigervncserver >/dev/null ;;
esac
command -v startxfce4 >/dev/null
case "${XDG_CONFIG_HOME:-}" in
    ''|"$HOME/.config") ;;
    *) echo 'A custom XDG configuration path needs manual review.' >&2; exit 1 ;;
esac
for existing in "$HOME/.vnc/xstartup" "$HOME/.vnc/Xtigervnc-session" \
    "$HOME/.config/tigervnc/xstartup" "$HOME/.config/tigervnc/config.pl" \
    "$HOME/.vnc/tigervnc.conf" "$HOME/.config/tigervnc/config"; do
    if [ -e "$existing" ] || [ -L "$existing" ]; then
        echo 'Existing TigerVNC configuration needs manual review.' >&2
        exit 1
    fi
done
case "$1" in
    legacy) directory="$HOME/.vnc" ;;
    xdg|fedora) directory="$HOME/.config/tigervnc" ;;
    *) exit 1 ;;
esac
umask 077
mkdir -p -- "$directory"
temp=$(mktemp "$directory/.server-launcher-vnc.XXXXXX")
trap 'rm -f -- "$temp"' EXIT
if [ "$1" = fedora ]; then
    printf '%s\n' 'session=xfce' 'localhost' > "$temp"
    ln -T -- "$temp" "$directory/config"
    printf '%s\n' 'Created TigerVNC user configuration. Review system overrides before starting the service.'
else
    printf '%s\n' '#!/bin/sh' 'unset SESSION_MANAGER DBUS_SESSION_BUS_ADDRESS' 'exec startxfce4' > "$temp"
    chmod 755 "$temp"
    ln -T -- "$temp" "$directory/xstartup"
    printf '%s\n' 'Created TigerVNC xstartup. Verify with a new loopback session through SSH.'
fi
