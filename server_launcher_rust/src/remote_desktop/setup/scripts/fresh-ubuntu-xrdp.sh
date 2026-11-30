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
if [ "$mode" != bind ] || [ -L "$guard" ] ||
   [ "$(cat -- "$guard")" != "$(printf '[Unit]\nConditionPathExists=!%s' "$guard")" ] ||
   [ ! -f "$config" ] || [ -L "$config" ]; then
    printf '%s\n' 'Expected XRDP startup guard or package configuration is missing. Review before starting XRDP.' >&2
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
            print "Unexpected XRDP package configuration. Startup remains blocked." > "/dev/stderr"
            exit 1
        }
    }
' "$config" > "$temporary"
ln -T -- "$config" "$backup"
mv -T -- "$temporary" "$config"
rm -- "$guard"
rmdir "$directory"
systemctl daemon-reload
printf 'XRDP configured for 127.0.0.1:3389. Original package config saved at %s.\n' "$backup"
