set -eu
[ "$(id -u)" -eq 0 ] || { echo 'Root privileges are required to create the TigerVNC mapping.' >&2; exit 1; }
desktop_user=${SUDO_USER:-}
case "$desktop_user" in
    [A-Za-z_]* ) ;;
    *) echo 'The SSH session user could not be identified safely.' >&2; exit 1 ;;
esac
case "$desktop_user" in
    *[!A-Za-z0-9_.-]*) echo 'The SSH session user name is not a valid account name.' >&2; exit 1 ;;
esac
account=$(getent passwd "$desktop_user") || { echo 'The SSH session user no longer exists.' >&2; exit 1; }
account_uid=$(printf '%s\n' "$account" | cut -d: -f3)
account_home=$(printf '%s\n' "$account" | cut -d: -f6)
account_shell=$(printf '%s\n' "$account" | cut -d: -f7)
case "$account_uid" in
    ''|*[!0-9]*) echo 'The SSH session account UID is invalid.' >&2; exit 1 ;;
esac
[ "$account_uid" -ge 1000 ] || { echo 'The SSH session user must be a regular account (UID 1000 or higher).' >&2; exit 1; }
case "$account_shell" in ''|*/nologin|*/false) echo 'The SSH session user does not have a normal login shell.' >&2; exit 1 ;; esac
case "$account_shell" in /*) [ -x "$account_shell" ] || { echo 'The SSH session login shell is unavailable.' >&2; exit 1; } ;; *) echo 'The SSH session login shell is invalid.' >&2; exit 1 ;; esac
case "$account_home" in
    /*) [ -d "$account_home" ] || { echo 'The SSH session user home directory is unavailable.' >&2; exit 1; } ;;
    *) echo 'The SSH session user has no absolute home directory.' >&2; exit 1 ;;
esac
directory=/etc/tigervnc
mapping=$directory/vncserver.users
[ -d "$directory" ] && [ ! -L "$directory" ] || { echo 'The TigerVNC configuration directory is missing or unsafe.' >&2; exit 1; }
[ "$(find "$directory" -maxdepth 0 -user root ! -perm /022 -print)" = "$directory" ] ||
    { echo 'TigerVNC configuration directory has unsafe ownership or permissions.' >&2; exit 1; }
umask 077
exec 9<"$directory"
flock -x -w 5 9 || { echo 'TigerVNC mapping is busy; try again.' >&2; exit 1; }
temp=$(mktemp "$directory/.server-launcher-vnc-map.XXXXXX")
trap 'rm -f -- "$temp"' EXIT
trap 'exit 1' HUP INT TERM
if [ -e "$mapping" ] || [ -L "$mapping" ]; then
    [ ! -L "$mapping" ] &&
        [ "$(find "$mapping" -maxdepth 0 -type f -user root ! -perm /022 -print)" = "$mapping" ] ||
        { echo 'TigerVNC mapping file has an unsafe type, owner or permissions.' >&2; exit 1; }
    backup=$(mktemp "$directory/.server-launcher-vnc-map-backup.XXXXXX")
    cat -- "$mapping" > "$backup"
    if ! awk '
        /^[[:space:]]*($|#)/ { next }
        !/^[[:space:]]*:[0-9]+[[:space:]]*=[[:space:]]*[a-zA-Z0-9_][a-zA-Z0-9_.-]*[[:space:]]*$/ { exit 1 }
        {
            display=$0
            sub(/^[[:space:]]*/, "", display)
            sub(/[[:space:]]*=.*/, "", display)
            if (substr(display, 2) + 0 == 1 || seen[display]++) exit 1
        }
    ' "$backup"; then
        rm -f -- "$backup"
        echo 'Display :1 is occupied or the existing mapping file needs manual review.' >&2
        exit 1
    fi
    printf 'TigerVNC mapping backup: %s\n' "$backup"
    cp --preserve=all -- "$mapping" "$temp"
    cat -- "$backup" > "$temp"
    printf '\n:1=%s\n' "$desktop_user" >> "$temp"
    [ ! -L "$mapping" ] && cmp -s -- "$mapping" "$backup" ||
        { echo 'TigerVNC mapping changed during setup; retry after scanning again.' >&2; exit 1; }
    mv -T -- "$temp" "$mapping"
else
    printf ':1=%s\n' "$desktop_user" > "$temp"
    chown root:root "$temp"
    chmod 0644 "$temp"
    ln -T -- "$temp" "$mapping" || { echo 'Could not create the mapping without replacing an existing file.' >&2; exit 1; }
fi
printf 'Assigned TigerVNC display :1 to the SSH user.\n'
