set -eu

command -v pgrep >/dev/null || { echo 'Could not check for running XFCE sessions.' >&2; exit 1; }
status=0
sessions=$(pgrep -x xfce4-session) || status=$?
case "$status" in
    0)
        echo 'XFCE is still running. Sign out of the listed desktops before uninstalling.' >&2
        for pid in $sessions; do
            case "$pid" in ''|*[!0-9]*) continue ;; esac
            ps -p "$pid" -o user= -o pid= -o tty= -o comm= 2>/dev/null || true
        done
        exit 1
        ;;
    1) ;;
    *) echo 'Could not confirm that XFCE sessions are stopped.' >&2; exit 1 ;;
esac

[ "${1:-}" = delete-data ] || exit 0
uid=$(id -u)
[ "$uid" -ge 1000 ] || { echo 'Use the regular desktop user to delete XFCE settings.' >&2; exit 1; }
home=${HOME:-}
account=$(getent passwd "$(id -un)")
[ "$(printf '%s\n' "$account" | cut -d: -f6)" = "$home" ] || exit 1
case "$home" in /*[!A-Za-z0-9_./-]*|/|'') exit 1 ;; /*) ;; *) exit 1 ;; esac
[ "${XDG_CONFIG_HOME:-$home/.config}" = "$home/.config" ] ||
    { echo 'Custom XFCE settings paths require manual review.' >&2; exit 1; }

config=$home/.config
if [ -e "$config" ] || [ -L "$config" ]; then
    [ -d "$config" ] && [ -x "$config" ] && [ "$(realpath -- "$config")" = "$config" ] ||
        { echo 'Preserved a nonstandard or inaccessible XFCE configuration parent.' >&2; exit 1; }
fi
target=$config/xfce4
[ -e "$target" ] || [ -L "$target" ] || exit 0
[ -d "$target" ] && [ "$(realpath -- "$target")" = "$target" ] ||
    { echo 'Preserved a nonstandard or symlinked XFCE settings path.' >&2; exit 1; }
[ -r /proc/self/mountinfo ] &&
    awk -v path="$target" '$5 == path || index($5, path "/") == 1 { found=1 } END { exit found }' /proc/self/mountinfo ||
    { echo 'Preserved XFCE settings because the directory contains a mount or mount state is unknown.' >&2; exit 1; }
foreign=$(find "$target" -xdev ! -uid "$uid" -print -quit)
if [ -n "$foreign" ]; then
    printf 'Preserved XFCE settings because this entry is owned by another user: %s\n' "$foreign" >&2
    exit 1
fi
# rm unlinks nested symlinks without traversing their targets.
rm -rf -- "$target"
echo 'Deleted the SSH user’s XFCE settings.'
