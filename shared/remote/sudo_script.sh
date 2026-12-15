# Password-only stdin; never source it or include it in the command arguments.
set +x
set +a
set -eu
sl_mask=$(umask)
umask 077
SL_REMOTE_SUDO=$(command -v sudo)
case "$SL_REMOTE_SUDO" in
    /*) ;;
    *) exit 126 ;;
esac
sl_dir=$(mktemp -d /tmp/.sl-remote-askpass.XXXXXXXXXX) || exit 126
trap 'rm -rf -- "$sl_dir"' 0
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
unset sl_secret
IFS= read -r sl_secret || exit 126
[ -n "$sl_secret" ] || exit 126
printf '%s\n' "$sl_secret" > "$sl_dir/password"
unset sl_secret
cat > "$sl_dir/askpass" <<'SL_ASKPASS'
#!/bin/sh
exec cat "${0%/*}/password"
SL_ASKPASS
cat > "$sl_dir/sudo" <<'SL_SUDO'
#!/bin/sh
export SUDO_ASKPASS="${0%/*}/askpass"
exec "$SL_REMOTE_SUDO" -A "$@"
SL_SUDO
chmod 700 "$sl_dir/askpass" "$sl_dir/sudo"
export SL_REMOTE_SUDO
PATH="$sl_dir:$PATH"
export PATH
umask "$sl_mask"
# The input stream carried only the credential; never expose it to the script.
"$1" -c "$2" </dev/null
