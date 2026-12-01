set -eu
export LC_ALL=C

is_xfce_graphical_session() {
    session=$1
    properties=$(loginctl --no-pager -p Type -p Scope -p User show-session "$session") || return 1
    type=$(printf '%s\n' "$properties" | sed -n 's/^Type=//p')
    scope=$(printf '%s\n' "$properties" | sed -n 's/^Scope=//p')
    uid=$(printf '%s\n' "$properties" | sed -n 's/^User=//p')
    case "$type" in x11|wayland) ;; *) return 1 ;; esac
    [ "$scope" = "session-$session.scope" ] || return 1
    case "/$(cat /proc/$$/cgroup)/" in
        */"$scope"/*) return 1 ;;
    esac
    case "$uid" in ''|*[!0-9]*) return 1 ;; esac
    [ "$uid" -ge 1000 ] || return 1
    pids=$(pgrep -u "$uid" -x xfce4-session) || return 1
    for pid in $pids; do
        case "$pid" in ''|*[!0-9]*) continue ;; esac
        if awk -F/ -v scope="$scope" '
            { for (i = 1; i <= NF; i++) if ($i == scope) found=1 }
            END { exit !found }
        ' "/proc/$pid/cgroup" 2>/dev/null; then
            return 0
        fi
    done
    return 1
}

listing=$(loginctl --no-pager --no-legend list-sessions)
while read -r session rest; do
    case "$session" in ''|*[!A-Za-z0-9]*) continue ;; esac
    if is_xfce_graphical_session "$session"; then
        printf 'Signing out graphical XFCE session %s.\n' "$session"
        loginctl --no-ask-password terminate-session "$session"
    fi
done <<ROWS
$listing
ROWS

# The next reviewed step checks all XFCE processes before any package is removed.
for attempt in 1 2 3 4 5 6 7 8 9 10; do
    status=0
    pgrep -x xfce4-session >/dev/null || status=$?
    [ "$status" -ne 1 ] || exit 0
    [ "$status" -eq 0 ] || exit 1
    sleep 1
done
echo 'An XFCE process remains. Sign out of any desktop the app could not identify.' >&2
exit 1
