/// Read Bluetooth state from a Linux SSH host without changing its radio state.
pub fn query_remote_bluetooth_status(host: &SshRemoteHost) -> Result<BluetoothSnapshot, String> {
    let script = r#"export LC_ALL=C
if ! command -v bluetoothctl >/dev/null 2>&1; then echo 'bluetoothctl is not installed' >&2; exit 127; fi
printf '__CONTROLLER__\n'
bluetoothctl show
printf '\n__DEVICES__\n'
bluetoothctl devices | while read -r kind mac rest; do
    [ "$kind" = Device ] || continue
    case "$mac" in [0-9A-Fa-f][0-9A-Fa-f]:[0-9A-Fa-f][0-9A-Fa-f]:[0-9A-Fa-f][0-9A-Fa-f]:[0-9A-Fa-f][0-9A-Fa-f]:[0-9A-Fa-f][0-9A-Fa-f]:[0-9A-Fa-f][0-9A-Fa-f]) ;; *) continue ;; esac
    printf '\n__DEVICE__%s\n' "$mac"
    bluetoothctl info "$mac"
done"#;
    let output = crate::remote::build_ssh_command(host, script)
        .output()
        .map_err(|e| format!("Failed to run remote bluetoothctl: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() { "Remote Bluetooth query failed".into() } else { stderr });
    }
    parse_remote_bluetooth_output(&String::from_utf8_lossy(&output.stdout))
}
