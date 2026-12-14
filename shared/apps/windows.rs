const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn cmd_exists(bin: &str) -> bool {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            if dir.join(bin).is_file() || dir.join(format!("{}.exe", bin)).is_file() {
                return true;
            }
        }
    }
    false
}

fn json_items(val: serde_json::Value) -> Vec<serde_json::Value> {
    match val {
        serde_json::Value::Array(arr) => arr,
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => Vec::new(),
    }
}

fn json_str(v: &serde_json::Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn parse_win_install_date(raw: &str) -> (Option<String>, Option<i64>) {
    let s = raw.trim();
    if s.len() == 8 && s.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(naive) = chrono::NaiveDate::parse_from_str(s, "%Y%m%d") {
            let formatted = naive.format("%Y-%m-%d").to_string();
            let ts = naive
                .and_hms_opt(0, 0, 0)
                .map(|dt| dt.and_utc().timestamp());
            return (Some(formatted), ts);
        }
    }
    (None, None)
}

fn discover_winget() -> Vec<AppEntry> {
    if !cmd_exists("winget") {
        return Vec::new();
    }
    let Ok(out) = hidden_cmd("winget")
        .args(["list", "--accept-source-agreements"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let mut apps = Vec::new();
    let mut past_sep = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("---") {
            past_sep = true;
            continue;
        }
        if !past_sep {
            continue;
        }
        // Winget columns are separated by 2+ spaces
        let cols: Vec<&str> = trimmed
            .split("  ")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if cols.len() < 2 {
            continue;
        }
        let name = cols[0].to_string();
        let id = cols[1].to_string();
        let version = cols.get(2).copied().unwrap_or("—").to_string();
        let source_col = cols.last().copied().unwrap_or("winget");

        apps.push(AppEntry {
            id: id.clone(),
            name,
            source: AppSource::Winget,
            version,
            size_bytes: None,
            size_display: "—".to_string(),
            publisher_or_origin: format!("Winget ({})", source_col),
            description: format!("Winget package ({})", id),
            categories: "Winget".to_string(),
            install_location: None,
            data_paths: Vec::new(),
            exec_cmd: None,
            uninstall_cmd: None,
            desktop_file: None,
            icon: None,
            installed_date: None,
            installed_timestamp: None,
            update_available: None,
            user_installed: true,
            can_launch: false,
            can_update: true,
            can_uninstall: true,
        });
    }
    apps
}

fn discover_scoop_and_choco() -> Vec<AppEntry> {
    let mut apps = Vec::new();

    if cmd_exists("scoop") {
        if let Ok(out) = hidden_cmd("scoop").args(["list"]).output() {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() >= 2 && cols[0] != "Name" && !cols[0].starts_with("---") {
                        let name = cols[0].to_string();
                        apps.push(AppEntry {
                            id: name.clone(),
                            name,
                            source: AppSource::Scoop,
                            version: cols[1].to_string(),
                            size_bytes: None,
                            size_display: "—".to_string(),
                            publisher_or_origin: "Scoop".to_string(),
                            description: "Scoop package".to_string(),
                            categories: "Scoop".to_string(),
                            install_location: None,
                            data_paths: Vec::new(),
                            exec_cmd: None,
                            uninstall_cmd: None,
                            desktop_file: None,
                            icon: None,
                            installed_date: None,
                            installed_timestamp: None,
                            update_available: None,
                            user_installed: true,
                            can_launch: false,
                            can_update: true,
                            can_uninstall: true,
                        });
                    }
                }
            }
        }
    }

    if cmd_exists("choco") {
        if let Ok(out) = hidden_cmd("choco").args(["list", "--local-only"]).output() {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() == 2 && !cols[0].eq_ignore_ascii_case("Chocolatey") {
                        let name = cols[0].to_string();
                        apps.push(AppEntry {
                            id: name.clone(),
                            name,
                            source: AppSource::Choco,
                            version: cols[1].to_string(),
                            size_bytes: None,
                            size_display: "—".to_string(),
                            publisher_or_origin: "Chocolatey".to_string(),
                            description: "Chocolatey package".to_string(),
                            categories: "Chocolatey".to_string(),
                            install_location: None,
                            data_paths: Vec::new(),
                            exec_cmd: None,
                            uninstall_cmd: None,
                            desktop_file: None,
                            icon: None,
                            installed_date: None,
                            installed_timestamp: None,
                            update_available: None,
                            user_installed: true,
                            can_launch: false,
                            can_update: true,
                            can_uninstall: true,
                        });
                    }
                }
            }
        }
    }

    apps
}

fn discover_repos() -> Vec<RepoEntry> {
    let mut repos = Vec::new();
    if cmd_exists("winget") {
        if let Ok(out) = hidden_cmd("winget").args(["source", "list"]).output() {
            if out.status.success() {
                let mut past_sep = false;
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let t = line.trim();
                    if t.starts_with("---") {
                        past_sep = true;
                        continue;
                    }
                    if !past_sep || t.is_empty() {
                        continue;
                    }
                    let cols: Vec<&str> = t.split_whitespace().collect();
                    if !cols.is_empty() {
                        let name = cols[0].to_string();
                        let url = cols.get(1).copied().unwrap_or("").to_string();
                        repos.push(RepoEntry {
                            id: name.clone(),
                            name,
                            source: "Winget".to_string(),
                            url_or_details: url,
                            enabled: true,
                        });
                    }
                }
            }
        }
    }
    repos
}

pub fn resolve_details(app: AppEntry, tx: Sender<AppsEvent>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let mut data_paths = app.data_paths.clone();
        populate_data_path_sizes(&mut data_paths);
        let _ = tx.send(AppsEvent::DetailsResolved {
            id: app.id,
            source: app.source,
            install_location: app.install_location,
            description: None,
            installed_date: app.installed_date,
            installed_timestamp: app.installed_timestamp,
            data_paths,
        });
        ctx.request_repaint();
    });
}
