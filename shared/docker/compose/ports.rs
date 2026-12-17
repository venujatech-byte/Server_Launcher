//! Parse Compose port mappings and classify published addresses.

use serde_json::Value;
use std::net::IpAddr;

pub(super) struct Port {
    pub(super) label: String,
    pub(super) public: Option<bool>,
}

pub(super) fn port(value: &Value) -> Option<Port> {
    let target = value["target"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port > 0)?;
    let published = match value.get("published") {
        None => None,
        Some(Value::String(port)) => {
            if let Some((start, end)) = port.split_once('-') {
                let start = start.parse::<u16>().ok()?;
                let end = end.parse::<u16>().ok()?;
                if start == 0 || start > end {
                    return None;
                }
                Some(format!("{start}-{end}"))
            } else {
                let port = port.parse::<u16>().ok()?;
                (port != 0).then(|| port.to_string())
            }
        }
        Some(port) => {
            let port = u16::try_from(port.as_u64()?).ok()?;
            (port != 0).then(|| port.to_string())
        }
    };
    let host = value["host_ip"].as_str().filter(|host| !host.is_empty());
    let ip = host.map(str::parse::<IpAddr>).transpose().ok()?;
    let protocol = match value["protocol"].as_str().unwrap_or("tcp") {
        protocol @ ("tcp" | "udp" | "sctp") => protocol,
        _ => return None,
    };
    let address = match ip {
        Some(IpAddr::V6(ip)) => format!("[{ip}]"),
        Some(IpAddr::V4(ip)) => ip.to_string(),
        None => "0.0.0.0".into(),
    };
    let label = if let Some(host_port) = published {
        format!("{address}:{host_port} → {target}/{protocol}")
    } else {
        format!("Dynamic host port on {address} → {target}/{protocol}")
    };
    Some(Port {
        label,
        public: Some(ip.is_none_or(|ip| !ip.is_loopback())),
    })
}

pub(super) fn port_caption(port: &Port) -> String {
    let address = if port.public == Some(false) && !port.label.starts_with("Dynamic") {
        port.label
            .rsplit_once(" → ")
            .and_then(|(host, container)| {
                host.rsplit_once(':')
                    .map(|(_, port)| format!("{port} → {container}"))
            })
            .unwrap_or_else(|| port.label.clone())
    } else {
        port.label.clone()
    };
    let exposure = match port.public {
        Some(false) => "Loopback only",
        Some(true) => "Public",
        None => "Exposure unknown",
    };
    format!("{address} · {exposure}")
}
