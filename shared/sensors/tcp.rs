/// Returns cumulative TCP payload counters for sockets whose owning PID is visible to this user.
fn collect_process_tcp_counters() -> HashMap<u32, (u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        let Ok(output) = Command::new("ss").args(["-tinpHO"]).output() else {
            return HashMap::new();
        };
        if !output.status.success() {
            return HashMap::new();
        }

        parse_process_tcp_counters(&String::from_utf8_lossy(&output.stdout))
    }
    #[cfg(not(target_os = "linux"))]
    {
        HashMap::new()
    }
}

fn parse_process_tcp_counters(output: &str) -> HashMap<u32, (u64, u64)> {
    let mut counters = HashMap::new();
    for line in output.lines() {
            let sent = line.split_whitespace()
                .find_map(|field| field.strip_prefix("bytes_sent:")?.parse::<u64>().ok());
            let received = line.split_whitespace()
                .find_map(|field| field.strip_prefix("bytes_received:")?.parse::<u64>().ok());
            let (Some(sent), Some(received)) = (sent, received) else { continue; };

            let mut remaining = line;
            let mut socket_pids = Vec::new();
            while let Some(offset) = remaining.find("pid=") {
                remaining = &remaining[offset + 4..];
                let digits = remaining.chars().take_while(char::is_ascii_digit).count();
                if digits == 0 {
                    break;
                }
                if let Ok(pid) = remaining[..digits].parse::<u32>() {
                    if !socket_pids.contains(&pid) {
                        socket_pids.push(pid);
                    }
                }
                remaining = &remaining[digits..];
            }

            for pid in socket_pids {
                let entry = counters.entry(pid).or_insert((0_u64, 0_u64));
                entry.0 = entry.0.saturating_add(received);
                entry.1 = entry.1.saturating_add(sent);
            }
    }
    counters
}
