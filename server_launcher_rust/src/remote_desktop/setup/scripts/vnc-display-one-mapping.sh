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
[ ! -e "$mapping" ] && [ ! -L "$mapping" ] || { echo 'An existing TigerVNC mapping file needs manual review; it was not changed.' >&2; exit 1; }
umask 077
temp=$(mktemp "$directory/.server-launcher-vnc-map.XXXXXX")
trap 'rm -f -- "$temp"' EXIT
trap 'exit 1' HUP INT TERM
printf ':%s=%s\n' 1 "$desktop_user" > "$temp"
chown root:root "$temp"
chmod 0644 "$temp"
ln -T -- "$temp" "$mapping" || { echo 'Could not create the mapping without replacing an existing file.' >&2; exit 1; }
printf 'Created TigerVNC display :1 mapping for the SSH user.\n'
