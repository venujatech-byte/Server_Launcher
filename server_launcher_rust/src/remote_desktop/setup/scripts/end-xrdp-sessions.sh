set -eu
export LC_ALL=C

xrdp_sessions() {
    listing=$(loginctl --no-pager --no-legend list-sessions) || return 1
    while read -r session rest; do
        case "$session" in ''|*[!a-zA-Z0-9]*) continue ;; esac
        if ! service=$(loginctl --no-pager --property=Service --value show-session "$session"); then
            # A user may sign out while the session list is being checked.
            current=$(loginctl --no-pager --no-legend list-sessions) || return 1
            if printf '%s\n' "$current" | awk -v id="$session" '$1 == id { found = 1 } END { exit !found }'; then
                return 1
            fi
            continue
        fi
        if [ "$service" = xrdp-sesman ]; then
            printf '%s\n' "$session"
        fi
    done <<ROWS
$listing
ROWS
}

sessions=$(xrdp_sessions)
for session in $sessions; do
    service=$(loginctl --no-pager --property=Service --value show-session "$session" 2>/dev/null) || continue
    if [ "$service" = xrdp-sesman ]; then
        printf 'Ending XRDP desktop session %s.\n' "$session"
        loginctl --no-ask-password terminate-session "$session"
    fi
done

for attempt in 1 2 3 4 5; do
    remaining=$(xrdp_sessions)
    if [ -z "$remaining" ]; then
        printf '%s\n' 'No XRDP desktop sessions remain in systemd-logind.'
        exit 0
    fi
    sleep 1
done
printf 'XRDP desktop sessions still present: %s\n' "$remaining" >&2
exit 1
