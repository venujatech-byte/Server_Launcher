set -eu

mode=${1-}
case "$mode" in
    legacy) relative_dir=.vnc; relative_file=passwd ;;
    xdg) relative_dir=.config/tigervnc; relative_file=passwd ;;
    *) echo 'Unsupported TigerVNC password path.' >&2; exit 2 ;;
esac
[ "$(id -u)" -ne 0 ] || { echo 'Use a regular SSH account.' >&2; exit 2; }
user=$(id -un)
home=${HOME-}
account=$(getent passwd "$user") || { echo 'The SSH account was not found.' >&2; exit 2; }
account_uid=$(printf '%s\n' "$account" | cut -d: -f3)
account_home=$(printf '%s\n' "$account" | cut -d: -f6)
account_shell=$(printf '%s\n' "$account" | cut -d: -f7)
case "$home" in /*) ;; *) echo 'Could not determine the SSH user home.' >&2; exit 2 ;; esac
[ "$home" = "$account_home" ] || { echo 'The SSH home does not match the account database.' >&2; exit 2; }
case "$account_uid" in ''|*[!0-9]*) echo 'The SSH account UID is invalid.' >&2; exit 2 ;; esac
[ "$account_uid" = "$(id -u)" ] && [ "$account_uid" -ge 1000 ] || { echo 'Use a regular non-root account (UID 1000 or higher).'; exit 2; }
case "$account_shell" in ''|*/nologin|*/false) echo 'The SSH account does not have a normal login shell.' >&2; exit 2 ;; esac
case "$account_shell" in /*) [ -x "$account_shell" ] || { echo 'The SSH account login shell is unavailable.' >&2; exit 2; } ;; *) echo 'The SSH account login shell is invalid.' >&2; exit 2 ;; esac
[ -d "$home" ] && [ ! -L "$home" ] || { echo 'The SSH user home is unsafe.' >&2; exit 2; }
target=$home/$relative_dir/$relative_file
dir=${target%/*}
if [ "${2:-}" = remove ]; then
    [ "$(realpath -e -- "$dir")" = "$dir" ] &&
        [ -f "$target" ] && [ ! -L "$target" ] &&
        [ "$(stat -c %u "$target")" = "$account_uid" ] ||
        { echo 'The TigerVNC password path or owner changed; the file was preserved.' >&2; exit 3; }
    case "$(stat -c %a "$target")" in
        400|600) ;;
        *) echo 'The TigerVNC password file permissions changed; the file was preserved.' >&2; exit 3 ;;
    esac
    rm -- "$target"
    echo 'Removed the SSH user’s TigerVNC password file.'
    exit 0
fi
[ ! -e "$target" ] && [ ! -L "$target" ] || { echo 'A TigerVNC password file already exists; it was not changed.' >&2; exit 3; }

if [ "$mode" = xdg ]; then
    config_dir=$home/.config
    [ ! -L "$config_dir" ] || { echo 'The XDG config directory is a symlink.' >&2; exit 3; }
    [ ! -e "$config_dir" ] || [ -d "$config_dir" ] || { echo 'The XDG config path is not a directory.' >&2; exit 3; }
    [ ! -e "$dir" ] || [ -d "$dir" ] || { echo 'The TigerVNC config path is not a directory.' >&2; exit 3; }
    [ ! -L "$dir" ] || { echo 'The TigerVNC config directory is a symlink.' >&2; exit 3; }
else
    [ ! -e "$dir" ] || [ -d "$dir" ] || { echo 'The VNC config path is not a directory.' >&2; exit 3; }
    [ ! -L "$dir" ] || { echo 'The VNC config directory is a symlink.' >&2; exit 3; }
fi
umask 077
mkdir -p -- "$dir"
[ ! -L "$dir" ] && [ "$(stat -c %u "$dir")" = "$(id -u)" ] || { echo 'The TigerVNC config directory is unsafe.' >&2; exit 3; }
tmp=$(mktemp "$dir/.server-launcher-passwd.XXXXXX")
trap 'rm -f -- "$tmp"' EXIT HUP INT TERM
chmod 600 "$tmp"
vncpasswd -f > "$tmp"
[ -s "$tmp" ] || { echo 'TigerVNC did not create a password value.' >&2; exit 4; }
ln -T -- "$tmp" "$target" || { echo 'Could not publish the password file; an existing path was left unchanged.' >&2; exit 3; }
echo 'TigerVNC password file created with owner-only permissions.'
