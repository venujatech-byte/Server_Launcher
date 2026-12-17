fn parse_network_address(value: &serde_json::Value, ipv4: bool) -> Option<String> {
    let text = value.as_str()?;
    let (address, prefix) = text.split_once('/')?;
    let prefix: u8 = prefix.parse().ok()?;
    if ipv4 {
        address.parse::<std::net::Ipv4Addr>().ok()?;
        if prefix > 32 { return None; }
    } else {
        address.parse::<std::net::Ipv6Addr>().ok()?;
        if prefix > 128 { return None; }
    }
    Some(text.to_owned())
}

fn parse_network_link_state(value: &serde_json::Value) -> Option<String> {
    match value.as_str()? {
        "up" => Some("Up".into()),
        "down" => Some("Down".into()),
        "dormant" => Some("Dormant".into()),
        "lowerlayerdown" => Some("Lower layer down".into()),
        "testing" => Some("Testing".into()),
        "unknown" => Some("Unknown".into()),
        "notpresent" => Some("Not present".into()),
        _ => None,
    }
}

fn parse_network_mac(value: &serde_json::Value) -> Option<String> {
    let address = value.as_str()?;
    let parts: Vec<_> = address.split(':').collect();
    (parts.len() == 6 && parts.iter().all(|part| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_hexdigit())))
        .then(|| address.to_owned())
}
