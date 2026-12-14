/// Query individual device info via `bluetoothctl info <mac>`
pub fn query_device_info(mac: &str) -> BluetoothDevice {
    if let Ok(out) = Command::new("bluetoothctl").args(["info", mac]).output() {
        if out.status.success() {
            return parse_device_info(mac, &String::from_utf8_lossy(&out.stdout));
        }
    }
    parse_device_info(mac, "")
}

fn parse_device_info(mac: &str, text: &str) -> BluetoothDevice {
    let mut dev = BluetoothDevice { mac: mac.to_string(), ..Default::default() };
    for line in text.lines() {
                let line = line.trim();
                if let Some(stripped) = line.strip_prefix("Name: ") {
                    dev.name = stripped.trim().to_string();
                } else if let Some(stripped) = line.strip_prefix("Alias: ") {
                    dev.alias = stripped.trim().to_string();
                } else if let Some(stripped) = line.strip_prefix("Icon: ") {
                    dev.icon = stripped.trim().to_string();
                } else if let Some(stripped) = line.strip_prefix("Paired: ") {
                    dev.paired = stripped.trim() == "yes";
                } else if let Some(stripped) = line.strip_prefix("Connected: ") {
                    dev.connected = stripped.trim() == "yes";
                } else if let Some(stripped) = line.strip_prefix("Trusted: ") {
                    dev.trusted = stripped.trim() == "yes";
                } else if let Some(stripped) = line.strip_prefix("Blocked: ") {
                    dev.blocked = stripped.trim() == "yes";
                } else if let Some(stripped) = line.strip_prefix("Battery Percentage: ") {
                    // Usually format: `0x50 (80)` or `80`
                    if let Some(open) = stripped.find('(') {
                        if let Some(close) = stripped.find(')') {
                            if let Ok(pct) = stripped[open + 1..close].trim().parse::<u8>() {
                                dev.battery_pct = Some(pct);
                            }
                        }
                    } else if let Ok(pct) = stripped.trim().parse::<u8>() {
                        dev.battery_pct = Some(pct);
                    }
                } else if let Some(stripped) = line.strip_prefix("RSSI: ") {
                    if let Ok(val) = stripped.trim().parse::<i16>() {
                        dev.rssi = Some(val);
                    }
                } else if let Some(stripped) = line.strip_prefix("UUID: ") {
                    dev.uuids.push(stripped.trim().to_string());
                }
    }

    if dev.name.is_empty() && !dev.alias.is_empty() {
        dev.name = dev.alias.clone();
    }
    if dev.name.is_empty() {
        dev.name = dev.mac.clone();
    }

    dev.name = clean_device_name(&dev.name);

    dev
}
