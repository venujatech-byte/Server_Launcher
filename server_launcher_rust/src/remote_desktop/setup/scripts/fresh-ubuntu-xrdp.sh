set -eu

config=/etc/xrdp/xrdp.ini
directory=/etc/systemd/system/xrdp.service.d
guard=$directory/00-server-launcher-install.conf
backup=$config.server-launcher-original

mode=$1
shift
if [ "$mode" = install ]; then
    if [ -e "$config" ] || [ -L "$config" ] ||
       [ "$(systemctl show -p LoadState --value xrdp.service)" != not-found ]; then
        printf '%s\n' 'Existing XRDP configuration or service detected. Scan again and use the manual instructions.' >&2
        exit 1
    fi

    mkdir "$directory"
    (
        set -C
        printf '[Unit]\nConditionPathExists=!%s\n' "$guard" > "$guard"
    )
    # Keep the persistent guard on failure so even a reboot cannot start an unconfigured XRDP.
    printf 'XRDP startup blocked by %s until loopback is configured.\n' "$guard"
    systemctl daemon-reload
    "$@"
    exit 0
fi
case "$mode" in
    bind)
        if [ -L "$guard" ] ||
           [ "$(cat -- "$guard")" != "$(printf '[Unit]\nConditionPathExists=!%s' "$guard")" ]; then
            printf '%s\n' 'Expected XRDP startup guard is missing.' >&2
            exit 1
        fi
        ;;
    bind-existing)
        fragment=$(systemctl show -p FragmentPath --value xrdp.service)
        dropins=$(systemctl show -p DropInPaths --value xrdp.service)
        case "$fragment" in
            /lib/systemd/system/xrdp.service|/usr/lib/systemd/system/xrdp.service) ;;
            *) printf '%s\n' 'XRDP uses a custom unit. Review its listener settings manually.' >&2; exit 1 ;;
        esac
        if [ -n "$dropins" ]; then
            printf '%s\n' 'XRDP has systemd drop-ins. Review them with systemctl cat xrdp.service before changing the listener.' >&2
            exit 1
        fi
        if [ -e /etc/default/xrdp ] && ! awk '
            /^[[:space:]]*(#|$)/ { next }
            # Ubuntu ships this SysV setting; the systemd unit ignores it.
            /^[[:space:]]*SESMAN_START=yes[[:space:]]*$/ { next }
            /^[[:space:]]*(XRDP|SESMAN|XRDP_SESMAN)_OPTIONS=(""|\047\047)?[[:space:]]*$/ { next }
            { exit 1 }
        ' /etc/default/xrdp; then
            printf '%s\n' 'XRDP has non-default startup settings in /etc/default/xrdp. Review them before changing the listener.' >&2
            exit 1
        fi
        backup=$config.server-launcher-before-loopback
        ;;
    *) exit 1 ;;
esac
if [ ! -f "$config" ] || [ -L "$config" ]; then
    printf '%s\n' 'Expected a regular XRDP configuration file.' >&2
    exit 1
fi
temporary=$(mktemp "$config.server-launcher.XXXXXX")
trap 'rm -f -- "$temporary"' EXIT
cp -p -- "$config" "$temporary"
awk '
    { line = $0; sub(/^[[:space:]]+/, "", line); sub(/[[:space:]]+$/, "", line) }
    tolower(line) == "[globals]" { globals = 1; sections++; print; next }
    line ~ /^\[/ { globals = 0 }
    globals && tolower(line) ~ /^port[[:space:]]*=/ {
        count++
        sub(/^[^=]*=[[:space:]]*/, "", line)
        if (line != "3389") unexpected = 1
        print "port=tcp://127.0.0.1:3389"
        next
    }
    { print }
    END {
        if (sections != 1 || count != 1 || unexpected) {
            print "Expected a single port=3389 entry in [Globals]. XRDP was not started." > "/dev/stderr"
            exit 1
        }
    }
' "$config" > "$temporary"
ln -T -- "$config" "$backup"
mv -T -- "$temporary" "$config"
if [ "$mode" = bind ]; then
    rm -- "$guard"
    rmdir "$directory"
    systemctl daemon-reload
fi
printf 'XRDP configured for 127.0.0.1:3389. Original package config saved at %s.\n' "$backup"
