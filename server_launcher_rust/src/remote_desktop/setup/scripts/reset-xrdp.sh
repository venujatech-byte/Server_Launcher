set -eu

packages=$(dpkg-query -W -f='${Package} ${db:Status-Status}\n')
if printf '%s\n' "$packages" | awk '$1 == "xrdp" && $2 != "not-installed" { found=1 } END { exit !found }'; then
    echo 'dpkg still records XRDP or its configuration. Residual cleanup was skipped.' >&2
    exit 1
fi

directory=/etc/systemd/system/xrdp.service.d
guard=$directory/00-server-launcher-install.conf
if [ ! -e "$guard" ] && [ ! -L "$guard" ]; then
    exit 0
fi
if [ "$(realpath -e -- "$directory")" != "$directory" ] ||
   [ "$(find "$directory" -maxdepth 0 -user root ! -perm /022 -print)" != "$directory" ] ||
   [ -L "$guard" ] ||
   [ "$(find "$guard" -maxdepth 0 -type f -user root ! -perm /022 -print)" != "$guard" ] ||
   ! printf '[Unit]\nConditionPathExists=!%s\n' "$guard" | cmp -s - "$guard"; then
    echo 'Preserved the unverified XRDP startup guard. Review it manually if needed.'
    exit 0
fi
rm -- "$guard"
systemctl daemon-reload
echo 'Removed the verified Server Launcher XRDP startup guard.'
