fn get_system_uptime() -> u64 {
    std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
        })
        .map(|s| s as u64)
        .unwrap_or(0)
}

fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{}d {}h {}m", days, hours, mins)
    } else if hours > 0 {
        format!("{}h {}m", hours, mins)
    } else {
        format!("{}m", mins)
    }
}

fn format_uptime_hms(secs: u64) -> String {
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{}:{:02}:{:02}", hours, mins, s)
}

fn sensor_network_rate(snap: &crate::sensors::SystemSensorsSnapshot, value: f64) -> String {
    if snap.network_rates_available {
        crate::sensors::format_rate(value)
    } else {
        "—".to_string()
    }
}

fn sensor_network_bytes(snap: &crate::sensors::SystemSensorsSnapshot, value: u64) -> String {
    if snap.network_stats_available {
        crate::sensors::format_bytes(value)
    } else {
        "—".to_string()
    }
}

fn wifi_channel_label(channel: u32, frequency_mhz: u32) -> String {
    match (channel, frequency_mhz) {
        (channel, frequency) if channel > 0 && frequency > 0 => {
            format!("Channel {channel} ({frequency} MHz)")
        }
        (channel, _) if channel > 0 => format!("Channel {channel}"),
        (_, frequency) if frequency > 0 => format!("{frequency} MHz"),
        _ => "Channel unavailable".into(),
    }
}
