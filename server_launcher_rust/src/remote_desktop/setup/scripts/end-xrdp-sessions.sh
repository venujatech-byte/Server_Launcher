set -eu
export LC_ALL=C

xrdp_sessions() {
    listing=$(loginctl --no-pager --no-legend list-sessions) || return 1
    while read -r session rest; do
        case "$session" in ''|*[!a-zA-Z0-9]*) continue ;; esac
        if ! properties=$(loginctl --no-pager -p Service -p State -p Scope show-session "$session"); then
            # A user may sign out while the session list is being checked.
            current=$(loginctl --no-pager --no-legend list-sessions) || return 1
            if printf '%s\n' "$current" | awk -v id="$session" '$1 == id { found = 1 } END { exit !found }'; then
                return 1
            fi
            continue
        fi
        service=$(printf '%s\n' "$properties" | sed -n 's/^Service=//p')
        [ "$service" = xrdp-sesman ] || continue
        state=$(printf '%s\n' "$properties" | sed -n 's/^State=//p')
        scope=$(printf '%s\n' "$properties" | sed -n 's/^Scope=//p')
        scope_state=unknown
        if [ "$state" = closing ] && [ "$scope" = "session-$session.scope" ]; then
            scope_state=$(systemctl show --property=ActiveState --value "$scope" 2>/dev/null) || scope_state=unknown
            case "$scope_state" in
                inactive|failed) continue ;;
            esac
        fi
        if [ "${1:-}" = status ]; then
            printf '%s (session: %s, scope: %s)\n' "$session" "${state:-unknown}" "${scope_state:-unknown}"
        else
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

# logind can keep the record after the session scope stops.
attempt=0
while [ "$attempt" -lt 20 ]; do
    remaining=$(xrdp_sessions status)
    if [ -z "$remaining" ]; then
        printf '%s\n' 'No running XRDP desktop sessions remain in systemd-logind.'
        exit 0
    fi
    attempt=$((attempt + 1))
    [ "$attempt" -eq 20 ] || sleep 1
done
printf 'Could not confirm these XRDP desktop sessions stopped:\n%s\n' "$remaining" >&2
exit 1
