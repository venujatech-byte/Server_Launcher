fn valid_bluetooth_address(mac: &str) -> bool {
    mac.len() == 17 && mac.split(':').count() == 6 && mac.split(':').all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Parse `bluetoothctl show` output into a BluetoothController struct.
fn parse_controller_show(output: &str) -> Option<BluetoothController> {
    let mut ctrl = BluetoothController::default();
    let mut found = false;
    let mut powered_reported = false;

    for line in output.lines() {
        let line = line.trim();
        if line.starts_with("Controller ") {
            found = true;
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 {
                ctrl.mac = parts[1].to_string();
            }
        } else if let Some(stripped) = line.strip_prefix("Name: ") {
            ctrl.name = stripped.trim().to_string();
        } else if let Some(stripped) = line.strip_prefix("Alias: ") {
            ctrl.alias = stripped.trim().to_string();
        } else if let Some(stripped) = line.strip_prefix("Powered: ") {
            powered_reported = matches!(stripped.trim(), "yes" | "no");
            ctrl.powered = stripped.trim() == "yes";
        } else if let Some(stripped) = line.strip_prefix("Discoverable: ") {
            ctrl.discoverable_reported = matches!(stripped.trim(), "yes" | "no");
            ctrl.discoverable = stripped.trim() == "yes";
        } else if let Some(stripped) = line.strip_prefix("Pairable: ") {
            ctrl.pairable = stripped.trim() == "yes";
        } else if let Some(stripped) = line.strip_prefix("Discovering: ") {
            ctrl.discovering = stripped.trim() == "yes";
        } else if let Some(stripped) = line.strip_prefix("Manufacturer: ") {
            ctrl.manufacturer = stripped.trim().to_string();
        } else if let Some(stripped) = line.strip_prefix("Version: ") {
            ctrl.version = stripped.trim().to_string();
        }
    }

    if found && powered_reported {
        Some(ctrl)
    } else {
        None
    }
}
