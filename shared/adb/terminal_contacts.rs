/// Launches an external host terminal running an interactive `adb -s <serial> shell`.
pub fn launch_external_adb_terminal(serial: &str) -> Result<(), String> {
    let script_dir = std::env::temp_dir();
    let safe_serial = if serial.trim().is_empty() {
        "default".to_string()
    } else {
        serial.replace(['.', ':', '-'], "_")
    };
    let script_path = script_dir.join(format!("launcher_adb_shell_{}.sh", safe_serial));

    let adb_target = if serial.trim().is_empty() {
        "adb shell".to_string()
    } else {
        format!("adb -s \"{}\" shell", serial.trim())
    };

    let script_content = format!(
r#"#!/usr/bin/env bash
echo "=========================================================="
echo " Server Launcher: Android ADB Interactive Shell"
echo " Device : {display_serial}"
echo "=========================================================="
echo "Connecting to {display_serial}..."
{adb_target}
EXIT_CODE=$?
echo ""
echo "ADB shell session closed (exit code: $EXIT_CODE)."
echo "Press Enter to exit."
read -r
"#,
        display_serial = if serial.trim().is_empty() { "default device" } else { serial.trim() },
        adb_target = adb_target,
    );

    let _ = std::fs::write(&script_path, script_content);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(&script_path) {
            let mut perms = metadata.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&script_path, perms);
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let script_str = script_path.to_string_lossy().to_string();
        let chosen = crate::service::find_terminal();
        let mut cmd;
        if let Some((term, args)) = chosen {
            cmd = Command::new(term);
            for arg in args {
                cmd.arg(arg);
            }
            cmd.arg(&script_str);
        } else {
            let fallbacks = [
                ("ptyxis", vec!["--new-window", "--", script_str.as_str()]),
                ("x-terminal-emulator", vec!["-e", script_str.as_str()]),
                ("gnome-terminal", vec!["--", script_str.as_str()]),
                ("kgx", vec!["-e", script_str.as_str()]),
                ("konsole", vec!["-e", script_str.as_str()]),
                ("xfce4-terminal", vec!["-e", script_str.as_str()]),
                ("alacritty", vec!["-e", script_str.as_str()]),
                ("kitty", vec![script_str.as_str()]),
                ("xterm", vec!["-e", script_str.as_str()]),
            ];

            for (term_bin, args) in fallbacks {
                let mut c = Command::new(term_bin);
                c.args(&args);
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt;
                    c.process_group(0);
                }
                if let Ok(mut child) = c.spawn() {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    return Ok(());
                }
            }

            return Err("No compatible terminal emulator (ptyxis, gnome-terminal, konsole, xterm) found.".to_string());
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd.spawn().map_err(|e| format!("Failed to spawn terminal: {}", e))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(&["/K", &format!("adb -s {} shell", serial)]);
        cmd.spawn().map_err(|e| format!("Failed to spawn cmd: {}", e))?;
        Ok(())
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// PHONE LINK SUITE: NOTIFICATIONS, CALLS, MESSAGING, GALLERY & QUICK CONTROLS
// ═════════════════════════════════════════════════════════════════════════════

pub fn format_timestamp_millis(ms: i64) -> String {
    if let Some(dt) = chrono::DateTime::from_timestamp_millis(ms) {
        let local_dt = chrono::DateTime::<chrono::Local>::from(dt);
        local_dt.format("%b %-d, %-I:%M %p").to_string()
    } else {
        "Recent".to_string()
    }
}

pub fn format_timestamp_secs(secs: i64) -> String {
    if let Some(dt) = chrono::DateTime::from_timestamp(secs, 0) {
        let local_dt = chrono::DateTime::<chrono::Local>::from(dt);
        local_dt.format("%b %-d, %-I:%M %p").to_string()
    } else {
        "Recent".to_string()
    }
}

/// Fetches active notifications from the Android device via `dumpsys notification`.
pub fn get_notifications(serial: Option<&str>) -> Vec<AdbNotification> {
    let mut notifications = Vec::new();
    if let Ok(raw) = adb_cmd(serial, &["shell", "dumpsys", "notification", "--noredact"])
        .or_else(|_| adb_cmd(serial, &["shell", "dumpsys", "notification"]))
    {
        let mut cur_pkg = String::new();
        let mut cur_id = String::new();
        let mut cur_title = String::new();
        let mut cur_text = String::new();
        let mut cur_subtext = String::new();
        let mut cur_time = String::new();

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.contains("NotificationRecord(") {
                if !cur_title.is_empty() || !cur_text.is_empty() {
                    let app_name = cur_pkg.rsplit('.').next().unwrap_or("App").to_string();
                    notifications.push(AdbNotification {
                        id: if cur_id.is_empty() { format!("notif_{}", notifications.len()) } else { cur_id.clone() },
                        package: cur_pkg.clone(),
                        app_name: clean_package_label(&app_name),
                        title: cur_title.clone(),
                        text: cur_text.clone(),
                        subtext: cur_subtext.clone(),
                        time_str: if cur_time.is_empty() { "Just now".to_string() } else { cur_time.clone() },
                        key: format!("{}:{}", cur_pkg, cur_id),
                    });
                    cur_title.clear();
                    cur_text.clear();
                    cur_subtext.clear();
                }

                // Extract package name
                if let Some(pkg_idx) = trimmed.find("pkg=") {
                    let rem = &trimmed[pkg_idx + 4..];
                    if let Some(end) = rem.find(|c: char| c.is_whitespace() || c == ':') {
                        cur_pkg = rem[..end].to_string();
                    }
                }
                if let Some(id_idx) = trimmed.find("id=") {
                    let rem = &trimmed[id_idx + 3..];
                    if let Some(end) = rem.find(|c: char| c.is_whitespace() || c == ':') {
                        cur_id = rem[..end].to_string();
                    }
                }
            } else if trimmed.starts_with("android.title=String (") {
                if let Some(val) = trimmed.strip_prefix("android.title=String (") {
                    cur_title = val.trim_end_matches(')').to_string();
                }
            } else if trimmed.starts_with("android.text=String (") {
                if let Some(val) = trimmed.strip_prefix("android.text=String (") {
                    cur_text = val.trim_end_matches(')').to_string();
                }
            } else if trimmed.starts_with("android.subText=String (") {
                if let Some(val) = trimmed.strip_prefix("android.subText=String (") {
                    cur_subtext = val.trim_end_matches(')').to_string();
                }
            } else if trimmed.starts_with("postTime=") {
                cur_time = "Recent".to_string();
            }
        }

        if !cur_title.is_empty() || !cur_text.is_empty() {
            let app_name = cur_pkg.rsplit('.').next().unwrap_or("App").to_string();
            notifications.push(AdbNotification {
                id: if cur_id.is_empty() { format!("notif_{}", notifications.len()) } else { cur_id.clone() },
                package: cur_pkg,
                app_name: clean_package_label(&app_name),
                title: cur_title,
                text: cur_text,
                subtext: cur_subtext,
                time_str: "Just now".to_string(),
                key: format!("k_{}", notifications.len()),
            });
        }
    }

    notifications
}

fn clean_package_label(pkg: &str) -> String {
    let mut chars = pkg.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

/// Fetches recent call logs from Android `content://call_log/calls`.
pub fn get_call_logs(serial: Option<&str>) -> Vec<AdbCallLogEntry> {
    let mut list = Vec::new();
    let query_args = &[
        "content",
        "query",
        "--uri",
        "content://call_log/calls",
        "--projection",
        "_id,number,name,date,duration,type",
        "--sort",
        "\"date DESC\"",
    ];

    let mut raw_opt = adb_cmd(serial, &[&["shell"], &query_args[..]].concat().as_slice()).ok();
    if let Some(ref raw) = raw_opt {
        if raw.contains("SecurityException") || raw.contains("Permission Denial") {
            // Attempt with root su -c if available
            raw_opt = adb_cmd(
                serial,
                &[
                    "shell",
                    "su",
                    "-c",
                    "content query --uri content://call_log/calls --projection _id,number,name,date,duration,type --sort 'date DESC'",
                ],
            )
            .ok();
        }
    }

    if let Some(raw) = raw_opt {
        for line in raw.lines() {
            let trimmed = line.trim();
            if !trimmed.starts_with("Row:") {
                continue;
            }

            let mut id = String::new();
            let mut number = String::new();
            let mut name = String::new();
            let mut duration = 0u64;
            let mut call_type = AdbCallType::Incoming;
            let mut date_millis: Option<i64> = None;

            for token in trimmed.split(',') {
                let kv = token.trim();
                if let Some(val) = kv.strip_prefix("_id=") {
                    id = val.to_string();
                } else if let Some(val) = kv.strip_prefix("number=") {
                    number = val.to_string();
                } else if let Some(val) = kv.strip_prefix("name=") {
                    if val != "NULL" {
                        name = val.to_string();
                    }
                } else if let Some(val) = kv.strip_prefix("duration=") {
                    duration = val.parse().unwrap_or(0);
                } else if let Some(val) = kv.strip_prefix("date=") {
                    date_millis = val.parse::<i64>().ok();
                } else if let Some(val) = kv.strip_prefix("type=") {
                    match val.trim() {
                        "1" => call_type = AdbCallType::Incoming,
                        "2" => call_type = AdbCallType::Outgoing,
                        "3" => call_type = AdbCallType::Missed,
                        _ => call_type = AdbCallType::Incoming,
                    }
                }
            }

            if !number.is_empty() {
                let display_name = if name.is_empty() { number.clone() } else { name };
                let dur_str = if call_type == AdbCallType::Missed {
                    "Missed".to_string()
                } else if duration == 0 {
                    "0s".to_string()
                } else if duration < 60 {
                    format!("{}s", duration)
                } else {
                    format!("{}m {}s", duration / 60, duration % 60)
                };
                let time_str = date_millis
                    .map(format_timestamp_millis)
                    .unwrap_or_else(|| "Recent".to_string());
                list.push(AdbCallLogEntry {
                    id,
                    number,
                    name: display_name,
                    call_type,
                    time_str,
                    duration_str: dur_str,
                });
            }
        }
    }

    list
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AdbContactEntry {
    pub id: String,
    pub name: String,
    pub number: String,
}

/// Fetches contacts from Android contacts content providers.
pub fn get_contacts(serial: Option<&str>) -> Result<Vec<AdbContactEntry>, String> {
    let mut list = Vec::new();
    let query = "content query --uri content://com.android.contacts/data/phones --projection _id:display_name:data1";
    let mut raw = adb_cmd(serial, &["shell", &format!("{query} 2>&1")])?;
    if raw.contains("Exception") || raw.contains("Permission Denial") || raw.contains("Error") {
        raw = adb_cmd(serial, &["shell", &format!("su -c '{query}' 2>&1")])
            .map_err(|_| "Contacts access denied by Android. Pairing Bluetooth does not grant contacts access.".to_string())?;
        if raw.contains("Exception") || raw.contains("denied") || raw.contains("not found") || raw.contains("Error") {
            return Err("Contacts access denied by Android. This device does not allow ADB to read its address book.".to_string());
        }
    }
    {
        for line in raw.lines() {
            let trimmed = line.trim();
            if !trimmed.starts_with("Row:") {
                continue;
            }
            let mut id = String::new();
            let mut name = String::new();
            let mut number = String::new();

            for token in trimmed.split(',') {
                let kv = token.trim();
                if let Some(val) = kv.strip_prefix("_id=") {
                    id = val.to_string();
                } else if let Some(val) = kv.strip_prefix("display_name=").or_else(|| kv.strip_prefix("name=")) {
                    if val != "NULL" {
                        name = val.to_string();
                    }
                } else if let Some(val) = kv.strip_prefix("data1=").or_else(|| kv.strip_prefix("number=")) {
                    if val != "NULL" {
                        number = val.to_string();
                    }
                }
            }
            if !number.is_empty() || !name.is_empty() {
                list.push(AdbContactEntry {
                    id: if id.is_empty() { list.len().to_string() } else { id },
                    name: if name.is_empty() { "Unnamed Contact".to_string() } else { name },
                    number,
                });
            }
        }
    }

    Ok(list)
}

fn phone_call_uri(number: &str) -> Result<String, String> {
    let number = number.trim();
    if number.chars().any(|c| !c.is_ascii_digit() && !"+*# ()-.".contains(c)) {
        return Err("Phone numbers may contain digits, a leading +, * or #".into());
    }
    let clean: String = number.chars().filter(|c| c.is_ascii_digit() || "+*#".contains(*c)).collect();
    if !clean.chars().any(|c| c.is_ascii_digit()) || clean.chars().skip(1).any(|c| c == '+') {
        return Err("Please enter a valid phone number".into());
    }
    Ok(format!("tel:{}", clean.replace('#', "%23")))
}
