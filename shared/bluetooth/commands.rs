fn run_bluetooth_command(args: &[&str]) -> Result<(), String> {
    let output = Command::new("bluetoothctl").args(["--timeout", "20"]).args(args).env("LC_ALL", "C")
        .output().map_err(|error| format!("Could not start bluetoothctl: {error}"))?;
    checked_bluetooth_result(output.status.success(), &String::from_utf8_lossy(&output.stdout), &String::from_utf8_lossy(&output.stderr))
}

fn read_controller() -> Result<BluetoothController, String> {
    let output = Command::new("bluetoothctl").arg("show").env("LC_ALL", "C").output()
        .map_err(|error| format!("Could not query Bluetooth controller: {error}"))?;
    checked_bluetooth_result(output.status.success(), &String::from_utf8_lossy(&output.stdout), &String::from_utf8_lossy(&output.stderr))?;
    parse_controller_show(&String::from_utf8_lossy(&output.stdout)).ok_or_else(|| "Bluetooth controller state is unavailable".into())
}

/// Set and verify the default Bluetooth controller's power state.
pub fn set_radio_power(on: bool) -> Result<(), String> {
    run_bluetooth_command(&["power", if on { "on" } else { "off" }])?;
    if read_controller()?.powered != on { return Err("Bluetooth radio did not reach the requested state".into()); }
    Ok(())
}

/// Set and verify whether the default controller is discoverable.
pub fn set_discoverable(on: bool) -> Result<(), String> {
    run_bluetooth_command(&["discoverable", if on { "on" } else { "off" }])?;
    let controller = read_controller()?;
    if !controller.discoverable_reported { return Err("Bluetooth discoverability state is unavailable".into()); }
    if controller.discoverable != on { return Err("Discoverability did not reach the requested state".into()); }
    Ok(())
}

fn valid_device_address(mac: &str) -> bool {
    let parts: Vec<_> = mac.split(':').collect();
    parts.len() == 6 && parts.iter().all(|part| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn run_device_command(action: &str, mac: &str) -> Result<(), String> {
    if !valid_device_address(mac) { return Err("Invalid Bluetooth device address".into()); }
    run_bluetooth_command(&[action, mac])
}

fn device_property_state(output: &str, property: &str) -> Option<bool> {
    output.lines().find_map(|line| {
        let (name, value) = line.trim().split_once(':')?;
        if name != property { return None; }
        match value.trim() { "yes" => Some(true), "no" => Some(false), _ => None }
    })
}

fn verify_device_property(mac: &str, property: &str, expected: bool) -> Result<(), String> {
    let output = Command::new("bluetoothctl").args(["--timeout", "20", "info", mac]).env("LC_ALL", "C")
        .output().map_err(|error| format!("Could not query Bluetooth device: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    checked_bluetooth_result(output.status.success(), &stdout, &String::from_utf8_lossy(&output.stderr))?;
    match device_property_state(&stdout, property) {
        Some(value) if value == expected => Ok(()),
        Some(_) => Err(format!("Bluetooth device {property} state did not change")),
        None => Err(format!("Bluetooth device {property} state is unavailable")),
    }
}

/// Connect to a device and check the reported connection state.
pub fn connect_device(mac: &str) -> Result<(), String> {
    run_device_command("connect", mac)?;
    verify_device_property(mac, "Connected", true)
}

/// Disconnect a device and check the reported connection state.
pub fn disconnect_device(mac: &str) -> Result<(), String> {
    run_device_command("disconnect", mac)?;
    verify_device_property(mac, "Connected", false)
}

/// Pair first, then trust the device only if pairing succeeded.
pub fn pair_and_trust(mac: &str) -> Result<(), String> {
    run_device_command("pair", mac)?;
    verify_device_property(mac, "Paired", true)?;
    run_device_command("trust", mac).map_err(|error| format!("Pairing completed, but trust failed: {error}"))?;
    verify_device_property(mac, "Trusted", true).map_err(|error| format!("Pairing completed, but trust could not be verified: {error}"))
}
