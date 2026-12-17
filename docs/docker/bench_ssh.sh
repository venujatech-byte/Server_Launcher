#!/usr/bin/env bash
# Time read-only Docker inventory commands on an existing, verified SSH host.
set -euo pipefail
export LC_ALL=C # Keep the CSV decimal point independent of the desktop locale.

: "${DOCKER_BENCH_HOST:?Set DOCKER_BENCH_HOST to an SSH alias or user@host}"
host=$DOCKER_BENCH_HOST
if [[ ! $host =~ ^[[:alnum:]_][[:alnum:]_.:@-]*$ ]]; then
    printf '%s\n' 'Use an SSH alias or user@host without spaces.' >&2
    exit 2
fi

ssh_base=(ssh -T -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=5
    -o ClearAllForwardings=yes -o ForwardAgent=no -o ForwardX11=no -o PermitLocalCommand=no
    -o ServerAliveInterval=15 -o ServerAliveCountMax=2)
cold=("${ssh_base[@]}" -o ControlMaster=no -o ControlPath=none -- "$host")
scratch=$(mktemp -d /tmp/sl-docker-bench.XXXXXXXX)
socket=$scratch/master
cleanup() {
    "${ssh_base[@]}" -S "$socket" -O exit -- "$host" >/dev/null 2>&1 || true
    rm -f -- "$socket"
    rmdir -- "$scratch"
}
trap cleanup EXIT

"${ssh_base[@]}" -S "$socket" -M -N -f -o ControlPersist=120s -- "$host"
warm=("${ssh_base[@]}" -S "$socket" -- "$host")

unset_docker='unset DOCKER_HOST DOCKER_CONTEXT DOCKER_TLS_VERIFY DOCKER_CERT_PATH DOCKER_CONFIG DOCKER_TLS DOCKER_API_VERSION DOCKER_DEFAULT_PLATFORM BUILDX_BUILDER BUILDKIT_HOST'
endpoint=$("${warm[@]}" "$unset_docker; docker context inspect --format '{{.Endpoints.docker.Host}}'")
if [[ $endpoint != unix:///* || $endpoint == unix:/// || $endpoint == *$'\n'* || $endpoint == *$'\r'* ]]; then
    printf '%s\n' 'The configured remote Docker context must resolve to a Unix socket.' >&2
    exit 1
fi
# The endpoint came from the remote CLI. Quote it as a single POSIX shell operand.
quoted_endpoint="'${endpoint//\'/\'\\\'\'}'"
prefix="$unset_docker; set -e; docker --host $quoted_endpoint"

operations=(
    "ps --all --no-trunc --format '{{json .}}'"
    "images --no-trunc --format '{{json .}}'"
    "volume ls --format '{{json .}}'"
    "network ls --no-trunc --format '{{json .}}'"
    "compose ls --all --format json"
)
labels=(containers images volumes networks compose)

# A missing plugin is reported without withholding the other measurements.
if ! "${warm[@]}" "$prefix compose version" >/dev/null 2>&1; then
    printf 'Compose version probe failed. Compose timings skipped.\n' >&2
    unset 'operations[4]' 'labels[4]'
fi

measure() {
    local TIMEFORMAT="$1,$2,%3R" row
    shift 2
    # Capture only Bash's timing line. Leave command diagnostics on the original stderr.
    row=$({ time "$@" >/dev/null 2>&3; } 2>&1) || return
    printf '%s\n' "$row"
} 3>&2

sequential_inventory() {
    local command
    for command in "${operations[@]}"; do
        "${warm[@]}" "$prefix $command" || return
    done
}

batch=$unset_docker'; set -e'
for command in "${operations[@]}"; do
    batch+="; docker --host $quoted_endpoint $command"
done

printf 'sample,operation,seconds\n'
for sample in 1 2 3; do
    measure "$sample" cold_ssh "${cold[@]}" true
    measure "$sample" warm_ssh "${warm[@]}" true
    for index in "${!operations[@]}"; do
        measure "$sample" "${labels[index]}" "${warm[@]}" "$prefix ${operations[index]}"
    done
    measure "$sample" sequential_inventory sequential_inventory
    measure "$sample" batched_inventory "${warm[@]}" "$batch"
done
