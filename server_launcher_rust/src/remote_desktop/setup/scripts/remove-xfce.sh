set -eu

command -v pgrep >/dev/null || { echo 'Could not check for running XFCE sessions.' >&2; exit 1; }
status=0
pgrep -x xfce4-session >/dev/null || status=$?
case "$status" in
    0) echo 'Log out of every XFCE session before removing the desktop.' >&2; exit 1 ;;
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

target=$home/.config/xfce4
[ -e "$target" ] || [ -L "$target" ] || exit 0
[ -d "$target" ] && [ "$(realpath -- "$target")" = "$target" ] ||
    { echo 'Preserved a nonstandard or symlinked XFCE settings path.' >&2; exit 1; }
[ -r /proc/self/mountinfo ] &&
    awk -v path="$target" '$5 == path || index($5, path "/") == 1 { found=1 } END { exit found }' /proc/self/mountinfo ||
    { echo 'Preserved XFCE settings because the directory contains a mount or mount state is unknown.' >&2; exit 1; }
unexpected=$(find "$target" -xdev \( ! -uid "$uid" -o -type l \) -print -quit)
[ -z "$unexpected" ] ||
    { echo 'Preserved XFCE settings containing a symlink or a file owned by another user.' >&2; exit 1; }
rm -rf -- "$target"
echo 'Deleted the SSH user’s XFCE settings.'
