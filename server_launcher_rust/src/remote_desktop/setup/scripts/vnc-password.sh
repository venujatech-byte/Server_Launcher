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
account_home=$(getent passwd "$user" | cut -d: -f6)
case "$home" in /*) ;; *) echo 'Could not determine the SSH user home.' >&2; exit 2 ;; esac
[ "$home" = "$account_home" ] || { echo 'The SSH home does not match the account database.' >&2; exit 2; }
[ -d "$home" ] && [ ! -L "$home" ] || { echo 'The SSH user home is unsafe.' >&2; exit 2; }
target=$home/$relative_dir/$relative_file
dir=${target%/*}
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
ln -- "$tmp" "$target" || { echo 'Could not publish the password file; an existing file was left unchanged.' >&2; exit 3; }
echo 'TigerVNC password file created with owner-only permissions.'
