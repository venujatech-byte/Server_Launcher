fn collect_proc_diskstats() -> HashMap<String, (u64, u64)> {
    let mut stats = HashMap::new();
    #[cfg(target_os = "linux")]
    if let Ok(content) = fs::read_to_string("/proc/diskstats") {
        stats = parse_proc_diskstats(&content);
    }
    stats
}

fn parse_proc_diskstats(content: &str) -> HashMap<String, (u64, u64)> {
    content.lines().filter_map(|line| {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let name = *parts.get(2)?;
        let read = parts.get(5)?.parse::<u64>().ok()?.saturating_mul(512);
        let written = parts.get(9)?.parse::<u64>().ok()?.saturating_mul(512);
        Some((name.to_string(), (read, written)))
    }).collect()
}

fn is_base_physical_disk(dev: &str) -> bool {
    if dev.starts_with("loop")
        || dev.starts_with("ram")
        || dev.starts_with("zram")
        || dev.starts_with("dm-")
        || dev.starts_with("nbd")
        || dev.starts_with("sr")
    {
        return false;
    }
    if dev.starts_with("sd") || dev.starts_with("vd") || dev.starts_with("hd") || dev.starts_with("xvd") {
        return !dev.chars().last().map(|c| c.is_ascii_digit()).unwrap_or(false);
    }
    if dev.starts_with("nvme") {
        let rest = if dev.len() > 4 { &dev[4..] } else { "" };
        return rest.contains('n') && !rest.contains('p');
    }
    if dev.starts_with("mmcblk") {
        let rest = if dev.len() > 6 { &dev[6..] } else { "" };
        return !rest.contains('p') && !rest.contains("boot");
    }
    if dev.starts_with("md") {
        return !dev.contains('p');
    }
    true
}
