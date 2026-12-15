fn parse_socket_stats(content: &str) -> Option<(usize, usize, usize)> {
    let value = |prefix: &str, key: &str| content.lines().find_map(|line| {
        if !line.starts_with(prefix) { return None; }
        let mut fields = line.split_whitespace().skip(1);
        while let (Some(field), Some(value)) = (fields.next(), fields.next()) {
            if field == key { return value.parse::<usize>().ok(); }
        }
        None
    });
    let (total, tcp, udp) = (value("sockets:", "used")?, value("TCP:", "inuse")?, value("UDP:", "inuse")?);
    Some((total.max(tcp.saturating_add(udp)), tcp, udp))
}

fn parse_active_sockets(value: &serde_json::Value) -> Option<Vec<crate::wifi::WifiActiveSocket>> {
    let rows = value.as_array()?;
    let parsed: Vec<_> = rows.iter().filter_map(|row| {
        let (Some(process), Some(proto), Some(port), Some(status)) = (
            row["process"].as_str().filter(|value| !value.trim().is_empty()),
            row["proto"].as_str().filter(|value| !value.trim().is_empty()),
            row["port"].as_str().filter(|value| !value.trim().is_empty()),
            row["status"].as_str().filter(|value| !value.trim().is_empty()),
        ) else { return None; };
        Some(crate::wifi::WifiActiveSocket {
            process: process.to_string(), proto: proto.to_string(), port: port.to_string(), status: status.to_string(),
        })
    }).collect();
    if !rows.is_empty() && parsed.is_empty() { None } else { Some(parsed) }
}

fn network_totals(networks: &[NetInterfaceInfo]) -> (u64, u64, f64, f64) {
    networks.iter().fold((0_u64, 0_u64, 0.0, 0.0), |(rx, tx, rx_rate, tx_rate), net| (
        rx.saturating_add(net.rx_bytes), tx.saturating_add(net.tx_bytes),
        rx_rate + net.rx_rate_bps, tx_rate + net.tx_rate_bps,
    ))
}

#[cfg(test)]
mod network_total_tests {
    use super::NetInterfaceInfo;
    #[test]
    fn remote_interface_metadata_rejects_missing_or_invalid_values() {
        assert_eq!(super::parse_network_address(&serde_json::json!("192.0.2.1/24"), true).as_deref(), Some("192.0.2.1/24"));
        assert_eq!(super::parse_network_address(&serde_json::json!("2001:db8::1/64"), false).as_deref(), Some("2001:db8::1/64"));
        assert_eq!(super::parse_network_address(&serde_json::json!("192.0.2.1/33"), true), None);
        assert_eq!(super::parse_network_address(&serde_json::json!("not an address"), false), None);
        assert_eq!(super::parse_network_link_state(&serde_json::json!("up")).as_deref(), Some("Up"));
        assert_eq!(super::parse_network_link_state(&serde_json::json!("unknown")).as_deref(), Some("Unknown"));
        assert_eq!(super::parse_network_link_state(&serde_json::Value::Null), None);
        assert_eq!(super::parse_network_mac(&serde_json::json!("00:11:22:aa:bb:cc")).as_deref(), Some("00:11:22:aa:bb:cc"));
        assert_eq!(super::parse_network_mac(&serde_json::json!("bad address")), None);
        assert_eq!(super::parse_network_mac(&serde_json::Value::Null), None);
    }
    #[test]
    fn counters_and_rates_include_the_same_interfaces() {
        let networks = vec![
            NetInterfaceInfo { name: "wlan0".into(), rx_bytes: 100, tx_bytes: 200, rx_rate_bps: 10.0, tx_rate_bps: 20.0, ..Default::default() },
            NetInterfaceInfo { name: "lo".into(), rx_bytes: 30, tx_bytes: 30, rx_rate_bps: 3.0, tx_rate_bps: 3.0, ..Default::default() },
            NetInterfaceInfo { name: "vpn0".into(), rx_bytes: 20, tx_bytes: 10, rx_rate_bps: 2.0, tx_rate_bps: 1.0, ..Default::default() },
        ];
        assert_eq!(super::network_totals(&networks), (150, 240, 15.0, 24.0));
    }
}

// shortcut: netsh remains a fallback when the optional native WLAN query is unavailable.
fn apply_remote_windows_wlan(interface: &mut NetInterfaceInfo, text: Option<&str>, native: &serde_json::Value) {
    if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
        let mut sections = Vec::<std::collections::HashMap<String, String>>::new();
        let mut fields = std::collections::HashMap::new();
        for line in text.lines().chain(std::iter::once("")) {
            if line.trim().is_empty() {
                if !fields.is_empty() { sections.push(std::mem::take(&mut fields)); }
            } else if let Some((key, value)) = line.split_once(':') {
                fields.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }
        if let Some(fields) = sections.into_iter().find(|fields| {
            fields.get("name").is_some_and(|name| name.eq_ignore_ascii_case(&interface.name))
        }) {
            let get = |key: &str| fields.get(key).map(String::as_str);
            interface.wifi_state = get("state").filter(|state| matches!(state.to_ascii_lowercase().as_str(), "connected" | "disconnected")).map(str::to_ascii_uppercase);
            interface.wifi_ssid = get("ssid").filter(|value| !value.is_empty()).map(str::to_owned);
            interface.wifi_bssid = get("bssid").map(|value| value.replace('-', ":").to_ascii_lowercase()).filter(|value| parse_network_mac(&serde_json::json!(value)).is_some());
            interface.wifi_signal_pct = get("signal").and_then(|value| value.trim_end_matches('%').parse::<u8>().ok()).filter(|value| *value <= 100);
            interface.wifi_channel = get("channel").and_then(|value| value.parse::<u32>().ok()).filter(|value| *value > 0);
            let receive = get("receive rate (mbps)");
            let transmit = get("transmit rate (mbps)");
            interface.wifi_rate = (receive.is_some() || transmit.is_some()).then(|| format!("RX {} / TX {} Mbps", receive.unwrap_or("—"), transmit.unwrap_or("—")));
            interface.wifi_security = get("authentication").filter(|value| !value.is_empty()).map(str::to_owned);
        }
    }
    let state = native["state"].as_str().map(str::to_ascii_uppercase);
    if let Some(state) = state.filter(|state| matches!(state.as_str(), "CONNECTED" | "DISCONNECTED")) { interface.wifi_state = Some(state); }
    if let Some(ssid) = native["ssid"].as_str().filter(|value| !value.is_empty()) { interface.wifi_ssid = Some(ssid.to_owned()); }
    if let Some(bssid) = native["bssid"].as_str().filter(|value| parse_network_mac(&serde_json::json!(value)).is_some()) { interface.wifi_bssid = Some(bssid.replace('-', ":").to_ascii_lowercase()); }
    if let Some(signal) = native["signal_pct"].as_u64().and_then(|value| u8::try_from(value).ok()).filter(|value| *value <= 100) { interface.wifi_signal_pct = Some(signal); }
    if let Some(channel) = native["channel"].as_u64().and_then(|value| u32::try_from(value).ok()).filter(|value| *value > 0) { interface.wifi_channel = Some(channel); }
    if let Some(rate) = native["rate"].as_str().filter(|value| !value.is_empty()) { interface.wifi_rate = Some(rate.to_owned()); }
    if let Some(security) = native["security"].as_str().filter(|value| !value.is_empty()) { interface.wifi_security = Some(security.to_owned()); }
}
