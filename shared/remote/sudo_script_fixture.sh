#!/bin/sh
# Linux-only synthetic check. PATH cannot resolve a system sudo.
set -eu
setup=$(cat "$(dirname "$0")/sudo_script.sh")
box=$(mktemp -d)
trap 'rm -rf -- "$box"' EXIT
for tool in sh cat chmod rm mktemp stat cmp; do
    ln -s "/usr/bin/$tool" "$box/$tool"
done
cd "$box"
printf '%s\n' "  fixture ' \$ quoted \\  " > expected
cat > sudo <<'FAKE'
#!/bin/sh
set -eu
[ "$1" = -A ] && [ "$2" = fixture ] || exit 1
dir=${SUDO_ASKPASS%/*}
[ "$(stat -c %a "$dir" "$dir/askpass" "$dir/sudo" "$dir/password")" = "700
700
700
600" ]
"$SUDO_ASKPASS" | cmp -s - expected
printf '%s\n' "$dir" > observed
exit 23
FAKE
chmod 700 sudo
for mask in 022 027; do
    umask "$mask"
    umask > original
    rc=0
    env -i PATH="$box" sh -c "$setup" sl-sudo sh \
        'umask > inherited; if read -r line; then exit 1; fi; sudo fixture' \
        <expected >out 2>err || rc=$?
    [ "$rc" = 23 ] && [ ! -s out ] && [ ! -s err ] || exit 1
    [ ! -e "$(cat observed)" ]
    cmp -s original inherited || { echo 'Unexpected script umask' >&2; exit 1; }
done
