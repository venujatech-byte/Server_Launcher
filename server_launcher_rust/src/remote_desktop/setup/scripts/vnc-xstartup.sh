set -eu
[ "$(id -u)" -ge 1000 ] || { echo 'Use a regular desktop account (UID 1000 or higher).' >&2; exit 1; }
action=install
if [ "${1:-}" = remove ]; then
    action=remove
    mode=${2:-}
else
    mode=${1:-}
fi
case "${HOME:-}" in
    /*) [ -d "$HOME" ] && [ ! -L "$HOME" ] || { echo 'The desktop account home directory is missing or unsafe.' >&2; exit 1; } ;;
    *) echo 'The desktop account has no absolute home directory.' >&2; exit 1 ;;
esac
if [ "$action" = install ]; then
    case "$mode" in
        fedora|rpm-legacy|rpm-xdg) command -v vncserver >/dev/null ;;
        *) command -v tigervncserver >/dev/null ;;
    esac
    command -v startxfce4 >/dev/null
    case "${XDG_CONFIG_HOME:-}" in
        ''|"$HOME/.config") ;;
        *) echo 'A custom XDG configuration path needs manual review.' >&2; exit 1 ;;
    esac
    for existing in "$HOME/.vnc/xstartup" "$HOME/.vnc/Xtigervnc-session" \
        "$HOME/.vnc/tigervnc.conf" "$HOME/.vnc/config" \
        "$HOME/.config/tigervnc/xstartup" "$HOME/.config/tigervnc/config.pl" \
        "$HOME/.config/tigervnc/config"; do
        if [ -e "$existing" ] || [ -L "$existing" ]; then
            echo 'Existing TigerVNC configuration needs manual review.' >&2
            exit 1
        fi
    done
    marker="$HOME/.server-launcher-vnc-session"
    [ ! -e "$marker" ] && [ ! -L "$marker" ] ||
        { echo 'A Server Launcher VNC marker already exists and needs manual review.' >&2; exit 1; }
fi
case "$mode" in
    legacy)
        directory="$HOME/.vnc"
        config_file="$directory/tigervnc.conf"
        startup_file="$directory/xstartup"
        config_contents='$localhost = "yes";'
        ;;
    xdg)
        directory="$HOME/.config/tigervnc"
        config_file="$directory/config.pl"
        startup_file="$directory/xstartup"
        config_contents='$localhost = "yes";'
        ;;
    fedora)
        directory="$HOME/.config/tigervnc"
        config_file="$directory/config"
        startup_file="$directory/config"
        config_contents=$(printf '%s\n' 'session=xfce' 'localhost')
        ;;
    rpm-legacy)
        directory="$HOME/.vnc"
        config_file="$directory/config"
        startup_file="$config_file"
        config_contents=$(printf '%s\n' 'session=xfce' 'localhost')
        ;;
    rpm-xdg)
        directory="$HOME/.config/tigervnc"
        config_file="$directory/config"
        startup_file="$config_file"
        config_contents=$(printf '%s\n' 'session=xfce' 'localhost')
        ;;
    *) echo 'Unsupported TigerVNC session template.' >&2; exit 1 ;;
esac
if [ "$action" = remove ]; then
    marker="$HOME/.server-launcher-vnc-session"
    marker_mode=$(head -c 16 "$marker" 2>/dev/null || true)
    [ -f "$marker" ] && [ ! -L "$marker" ] && [ "$marker_mode" = "$mode" ] ||
        { echo 'No matching Server Launcher ownership marker was found.' >&2; exit 1; }
    for path in "$HOME/.vnc" "$HOME/.config" "$HOME/.config/tigervnc"; do
        [ ! -L "$path" ] || { echo 'A TigerVNC configuration directory is a symbolic link.' >&2; exit 1; }
    done
    [ -f "$config_file" ] && [ ! -L "$config_file" ] &&
        [ -f "$startup_file" ] && [ ! -L "$startup_file" ] ||
        { echo 'A recorded TigerVNC file is missing or is no longer a regular file.' >&2; exit 1; }
    expected_config=$(mktemp "$HOME/.server-launcher-remove.XXXXXX")
    expected_startup=
    cleanup_expected() {
        rm -f -- "$expected_config"
        [ -z "$expected_startup" ] || rm -f -- "$expected_startup"
    }
    trap cleanup_expected EXIT
    printf '%s\n' "$config_contents" > "$expected_config"
    cmp -s "$expected_config" "$config_file" ||
        { echo 'The TigerVNC configuration changed after Server Launcher created it; leaving it untouched.' >&2; exit 1; }
    if [ "$startup_file" != "$config_file" ]; then
        expected_startup=$(mktemp "$HOME/.server-launcher-remove.XXXXXX")
        printf '%s\n' '#!/bin/sh' 'unset SESSION_MANAGER DBUS_SESSION_BUS_ADDRESS' 'exec startxfce4' > "$expected_startup"
        chmod 755 "$expected_startup"
        cmp -s "$expected_startup" "$startup_file" ||
            { echo 'The TigerVNC startup file changed after Server Launcher created it; leaving it untouched.' >&2; exit 1; }
    fi
    rm -- "$config_file"
    [ "$startup_file" = "$config_file" ] || rm -- "$startup_file"
    rm -- "$marker"
    printf 'Removed unchanged Server Launcher TigerVNC configuration for %s.\n' "$mode"
    exit 0
fi
for path in "$HOME/.vnc" "$HOME/.config" "$HOME/.config/tigervnc"; do
    if [ -L "$path" ]; then
        echo 'A TigerVNC configuration directory is a symbolic link and needs manual review.' >&2
        exit 1
    fi
done
umask 077
mkdir -p -- "$directory"
config_created=0
startup_created=0
marker_created=0
config_temp=
marker_temp=
temp=
cleanup() {
    if [ "$marker_created" != 1 ]; then
        if [ "$startup_created" = 1 ] && [ -e "$startup_file" ] &&
           [ ! -L "$startup_file" ] && [ "$temp" -ef "$startup_file" ]; then
            rm -f -- "$startup_file"
        fi
        if [ "$config_created" = 1 ] && [ -e "$config_file" ] &&
           [ ! -L "$config_file" ] && [ "$config_temp" -ef "$config_file" ]; then
            rm -f -- "$config_file"
        fi
    fi
    [ -z "${config_temp:-}" ] || rm -f -- "$config_temp"
    [ -z "${marker_temp:-}" ] || rm -f -- "$marker_temp"
    [ -z "${temp:-}" ] || rm -f -- "$temp"
}
case "$mode" in
    fedora|rpm-legacy|rpm-xdg) ;;
    *)
    config_temp=$(mktemp "$directory/.server-launcher-vnc-config.XXXXXX")
    trap cleanup EXIT
    printf '%s\n' "$config_contents" > "$config_temp"
    config_created=1
    ln -T -- "$config_temp" "$config_file"
    ;;
esac
temp=$(mktemp "$directory/.server-launcher-vnc.XXXXXX")
trap cleanup EXIT
case "$mode" in
    fedora|rpm-legacy|rpm-xdg)
    printf '%s\n' "$config_contents" > "$temp"
    ln -T -- "$temp" "$config_file"
    startup_created=1
    printf '%s\n' 'Created TigerVNC user configuration. Review system overrides before starting the service.'
    ;;
    *)
    printf '%s\n' '#!/bin/sh' 'unset SESSION_MANAGER DBUS_SESSION_BUS_ADDRESS' 'exec startxfce4' > "$temp"
    chmod 755 "$temp"
    ln -T -- "$temp" "$directory/xstartup"
    startup_file="$directory/xstartup"
    startup_created=1
    printf '%s\n' 'Created TigerVNC localhost config and XFCE xstartup. Verify with a new session through SSH.'
    ;;
esac
marker_temp=$(mktemp "$HOME/.server-launcher-vnc-marker.XXXXXX")
printf '%s\n' "$mode" > "$marker_temp"
chmod 600 "$marker_temp"
ln -T -- "$marker_temp" "$HOME/.server-launcher-vnc-session"
marker_created=1
printf '%s\n' 'Recorded Server Launcher ownership for the new TigerVNC configuration.'
