use super::*;

#[test]
fn test_openpty() {
    #[cfg(unix)]
    unsafe {
        use std::os::unix::io::FromRawFd;
        use std::process::Stdio;
        use std::io::{Read, Write};

        let mut master = 0;
        let mut slave = 0;
        let res = libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        assert_eq!(res, 0);

        // Configure termios to disable echo
        let mut termios: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(slave, &mut termios) == 0 {
            termios.c_lflag &= !libc::ECHO;
            libc::tcsetattr(slave, libc::TCSANOW, &termios);
        }

        // Set terminal size
        let ws = libc::winsize {
            ws_row: 24,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        libc::ioctl(master, libc::TIOCSWINSZ, &ws);

        let slave_in = Stdio::from_raw_fd(libc::dup(slave));
        let slave_out = Stdio::from_raw_fd(libc::dup(slave));
        let slave_err = Stdio::from_raw_fd(slave);

        let mut child = Command::new("node")
            .args(["-i"]) // interactive node REPL
            .stdin(slave_in)
            .stdout(slave_out)
            .stderr(slave_err)
            .spawn()
            .expect("failed to spawn node");

        let master_write_fd = libc::dup(master);
        let mut master_writer = std::fs::File::from_raw_fd(master_write_fd);
        let mut master_reader = std::fs::File::from_raw_fd(master);

        // Send input to REPL
        writeln!(master_writer, "100 + 234").expect("failed to write to master");
        writeln!(master_writer, ".exit").expect("failed to write exit");

        let mut output = String::new();
        let mut buf = [0u8; 1024];
        while let Ok(n) = master_reader.read(&mut buf) {
            if n == 0 { break; }
            output.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        let _ = child.wait();
        println!("REPL output:\n{}", output);
        assert!(output.contains("334"));
    }
}

#[test]
fn test_strip_ansi() {
    let input = "\x1b[32mSuccess!\x1b[0m \x1b[1;31mError text\x1b[0m\r\n";
    let cleaned = strip_ansi(input);
    assert_eq!(cleaned, "Success! Error text\n");
}

#[cfg(not(target_os = "windows"))]
#[test]
fn external_terminal_quotes_display_values() {
    let script = terminal::external_terminal_script("Pat’s server", 0, 80, "/tmp/Pat's files", "printf '%s' hello");
    assert!(script.contains("cd -- '/tmp/Pat'\\''s files'"));
    assert!(script.contains("' Command : printf '\\''%s'\\'' hello'"));
}

#[test]
fn oversized_log_entry_is_truncated_at_a_utf8_boundary() {
    let normal = LogEntry::new("ordinary output".into(), LogKind::Stdout);
    assert_eq!(&*normal.text, "ordinary output");

    let entry = LogEntry::new("界".repeat(MAX_LOG_ENTRY_BYTES), LogKind::Stdout);
    assert!(entry.text.len() <= MAX_LOG_ENTRY_BYTES);
    assert!(entry.text.ends_with("[truncated]"));
    assert!(!entry.text.contains('�'));
}

#[test]
fn test_push_log_line_classification() {
    let logs = Arc::new(Mutex::new(VecDeque::new()));
    push_log_line("\x1b[31mError: connection refused\x1b[0m", &logs, 100, LogKind::Stdout);
    push_log_line("\x1b[33mWarning: low disk space\x1b[0m", &logs, 100, LogKind::Stdout);
    push_log_line("Server ready on port 3000", &logs, 100, LogKind::Stdout);

    let locked = logs.lock().unwrap();
    assert_eq!(locked.len(), 3);
    assert_eq!(locked[0].kind, LogKind::Error);
    assert_eq!(locked[0].text.as_ref(), "Error: connection refused");
    assert_eq!(locked[1].kind, LogKind::Warning);
    assert_eq!(locked[1].text.as_ref(), "Warning: low disk space");
    assert_eq!(locked[2].kind, LogKind::Stdout);
    assert_eq!(locked[2].text.as_ref(), "Server ready on port 3000");
}

#[test]
fn test_push_log_line_empty() {
    let logs = Arc::new(Mutex::new(VecDeque::new()));
    push_log_line("\r\n", &logs, 100, LogKind::Stdout);
    push_log_line("", &logs, 100, LogKind::Stdout);
    let locked = logs.lock().unwrap();
    assert_eq!(locked.len(), 0);
}

#[test]
fn test_service_send_input_stopped_warning() {
    let cfg = ServerConfig {
        key: "test_srv".to_string(),
        name: "Test Server".to_string(),
        command: "echo test".to_string(),
        cwd: ".".to_string(),
        port: 3000,
        auto_restart: false,
        autostart: false,
        group: "default".to_string(),
        env: std::collections::HashMap::new(),
        actions: Vec::new(),
        links: Vec::new(),
        stop_command: String::new(),
        own_console: false,
        ..Default::default()
    };
    let s = Service::new(cfg);
    assert!(!s.is_active());

    s.send_input("h");
    let logs = s.logs.lock().unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].kind, LogKind::Warning);
    assert!(logs[0].text.contains("Cannot send 'h': server is not running or stdin is closed."));
}

fn identity_test_config() -> ServerConfig {
    ServerConfig {
        key: format!("identity_test_{}_{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()),
        command: "python run.py".into(), cwd: ".".into(), port: 5173,
        ..Default::default()
    }
}

#[test]
fn process_records_reject_unsafe_keys_and_keep_legacy_records_readable() {
    let mut config = identity_test_config();
    for key in ["../outside", "..", "bad/key", "bad\\key", "C:drive"] {
        config.key = key.into();
        assert!(pid_file(&config).is_err());
        assert!(write_identity(&config, &ProcessIdentity { key: key.into(), command: String::new(), cwd: String::new(), pid: 1, start_time: 1 }).is_err());
        assert!(read_process_record(&config).is_none());
    }

    config.key = format!("legacy_record_{}", std::process::id());
    let path = pid_file(&config).unwrap();
    std::fs::write(&path, std::process::id().to_string()).unwrap();
    assert!(matches!(read_process_record(&config), Some(ProcessRecord::Legacy(pid)) if pid == std::process::id()));

    let mut interrupted = tempfile::NamedTempFile::new_in(std::env::temp_dir()).unwrap();
    std::io::Write::write_all(&mut interrupted, b"{\"partial\":").unwrap();
    drop(interrupted);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), std::process::id().to_string());
    assert!(matches!(read_process_record(&config), Some(ProcessRecord::Legacy(_))));

    let identity = ProcessIdentity { key: config.key.clone(), command: config.command.clone(), cwd: config.cwd.clone(), pid: 1, start_time: 1 };
    write_identity(&config, &identity).unwrap();
    assert!(matches!(read_process_record(&config), Some(ProcessRecord::Identity(record)) if record.key == config.key));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn process_tree_includes_nested_children_once_and_ignores_other_roots() {
    let pid = Pid::from_u32;
    let parents = [
        (pid(3), Some(pid(2))), (pid(2), Some(pid(1))),
        (pid(4), Some(pid(3))), (pid(2), Some(pid(1))),
        (pid(9), None), (pid(10), Some(pid(9))),
        (pid(1), Some(pid(4))),
    ];
    let mut tree = process_tree_pids(pid(1), parents);
    tree.sort_unstable();
    assert_eq!(tree, vec![pid(1), pid(2), pid(3), pid(4)]);
    assert_eq!(process_tree_pids(pid(7), parents), vec![pid(7)]);
}

#[test]
fn scheduled_process_refresh_measures_busy_cpu_without_liveness_interference() {
    let pid = Pid::from_u32(std::process::id());
    let mut sys = System::new();
    refresh_process_metrics(&mut sys);
    // The first interval can still be warmup for a process whose initial CPU ticks were zero.
    for _ in 0..2 {
        let until = std::time::Instant::now() + sysinfo::MINIMUM_CPU_UPDATE_INTERVAL + Duration::from_millis(100);
        let mut value = 1_u64;
        while std::time::Instant::now() < until {
            value = std::hint::black_box(value.wrapping_mul(3).wrapping_add(1));
        }
        assert!(refresh_process_alive(pid.as_u32()));
        refresh_process_metrics(&mut sys);
    }
    assert!(sys.process(pid).unwrap().cpu_usage() > 0.0);
}

#[cfg(unix)]
#[test]
fn dead_processes_are_not_reported_alive_from_stale_sysinfo_entries() {
    let mut child = Command::new("sleep").arg("60").spawn().unwrap();
    let pid = child.id();
    let mut sys = System::new();
    refresh_process_metrics(&mut sys);
    assert!(refresh_process_alive(pid));
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(sys.process(Pid::from_u32(pid)).is_some());
    assert!(!refresh_process_alive(pid));
}

#[test]
fn process_identity_rejects_reused_pids_and_changed_configs() {
    let config = identity_test_config();
    let record = ProcessIdentity { key: config.key.clone(), command: config.command.clone(), cwd: config.cwd.clone(), pid: 123, start_time: 456 };
    assert!(record.matches(&config, 123, 456));
    assert!(!record.matches(&config, 124, 456));
    assert!(!record.matches(&config, 123, 457));
    assert!(!ProcessIdentity { start_time: 0, ..record.clone() }.matches(&config, 123, 0));
    for other in [
        ServerConfig { key: "another config".into(), ..config.clone() },
        ServerConfig { command: "npm run dev".into(), ..config.clone() },
        ServerConfig { cwd: "another directory".into(), ..config.clone() },
    ] { assert!(!record.matches(&other, 123, 456)); }
}

#[test]
fn shared_ports_reconnect_only_the_recorded_config_on_restart_and_refresh() {
    let owner = identity_test_config();
    let other = identity_test_config();
    let pid = std::process::id();
    write_process_record(&owner, pid).unwrap();
    let mut services = vec![Service::new(other), Service::new(owner.clone())];
    reconnect_services(&mut services);
    assert_eq!(services[0].state, ServiceState::Stopped);
    assert_eq!(services[0].pid, None);
    assert_eq!(services[1].state, ServiceState::Running);
    assert_eq!(services[1].pid, Some(pid));
    // Refresh must not let a second config take ownership of an already attached PID.
    write_process_record(&services[0].config, pid).unwrap();
    reconnect_services(&mut services);
    assert_eq!(services[0].state, ServiceState::Stopped);
    assert_eq!(services[1].pid, Some(pid));
    for service in services { if let Ok(path) = pid_file(&service.config) { let _ = std::fs::remove_file(path); } }
}

#[test]
fn conflicting_records_and_stale_start_times_do_not_attach() {
    let first = identity_test_config();
    let second = identity_test_config();
    let pid = std::process::id();
    write_process_record(&first, pid).unwrap();
    write_process_record(&second, pid).unwrap();
    let mut services = vec![Service::new(first), Service::new(second)];
    reconnect_services(&mut services);
    assert!(services.iter().all(|service| service.state == ServiceState::Stopped));
    let ProcessRecord::Identity(mut identity) = read_process_record(&services[0].config).unwrap() else { panic!("Expected identity record"); };
    identity.start_time += 1;
    write_identity(&services[0].config, &identity).unwrap();
    reconnect_services(&mut services[..1]);
    assert_eq!(services[0].state, ServiceState::Stopped);
    for service in services { if let Ok(path) = pid_file(&service.config) { let _ = std::fs::remove_file(path); } }
}

#[test]
fn legacy_records_migrate_but_duplicate_pid_claims_are_rejected() {
    let pid = std::process::id();
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), false, sysinfo::ProcessRefreshKind::nothing()
        .with_cmd(sysinfo::UpdateKind::Always).with_cwd(sysinfo::UpdateKind::Always));
    let process = sys.process(Pid::from_u32(pid)).unwrap();
    let mut config = identity_test_config();
    config.command = process.cmd().iter().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>().join(" ");
    config.cwd = process.cwd().unwrap().to_string_lossy().into_owned();
    let mut duplicate = config.clone();
    duplicate.key = identity_test_config().key;
    for config in [&config, &duplicate] { std::fs::write(pid_file(config).unwrap(), pid.to_string()).unwrap(); }
    let mut services = vec![Service::new(config), Service::new(duplicate)];
    reconnect_services(&mut services);
    assert!(services.iter().all(|service| service.state == ServiceState::Stopped));
    // With only one claim, a validated old integer PID file becomes an identity record.
    reconnect_services(&mut services[..1]);
    assert_eq!(services[0].pid, Some(pid));
    assert!(matches!(read_process_record(&services[0].config), Some(ProcessRecord::Identity(_))));
    for service in services { if let Ok(path) = pid_file(&service.config) { let _ = std::fs::remove_file(path); } }
}

#[test]
fn legacy_pid_files_require_command_and_directory_evidence() {
    let config = identity_test_config();
    let cwd = std::env::current_dir().unwrap();
    let args = ["sh".into(), "-c".into(), config.command.clone().into()];
    assert!(legacy_process_matches(&config, &args, Some(&cwd)));
    assert!(!legacy_process_matches(&config, &args, None));
    assert!(!legacy_process_matches(&config, &["node".into(), "other.js".into()], Some(&cwd)));
    assert!(matches!(serde_json::from_str::<ProcessRecord>("123\n").unwrap(), ProcessRecord::Legacy(123)));
    assert!(serde_json::from_str::<ProcessRecord>("not a pid").is_err());
    let console = ServerConfig { own_console: true, ..config.clone() };
    let wrapper = std::env::temp_dir().join(format!("launcher_{}.sh", config.key));
    assert!(legacy_process_matches(&console, &["bash".into(), wrapper.into_os_string()], Some(&cwd)));
}

#[test]
fn test_service_attach_existing_and_stop() {
    let cfg = ServerConfig {
        key: "test_attach".to_string(),
        name: "Attach Test".to_string(),
        command: "sleep 10".to_string(),
        cwd: ".".to_string(),
        port: 8080,
        auto_restart: false,
        autostart: false,
        group: "default".to_string(),
        env: std::collections::HashMap::new(),
        actions: Vec::new(),
        links: Vec::new(),
        stop_command: String::new(),
        own_console: false,
        ..Default::default()
    };
    let mut s = Service::new(cfg);
    assert_eq!(s.state, ServiceState::Stopped);
    assert!(!s.is_active());

    // Attach to current test process PID
    let current_pid = std::process::id();
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(current_pid)]), false, sysinfo::ProcessRefreshKind::nothing());
    let start_time = sys.process(Pid::from_u32(current_pid)).unwrap().start_time();
    s.attach_existing(current_pid, start_time);

    assert_eq!(s.state, ServiceState::Running);
    assert_eq!(s.pid, Some(current_pid));
    assert!(s.port_open);
    assert!(s.is_active());

    let logs = s.logs.lock().unwrap();
    assert!(logs.iter().any(|entry| entry.text.contains("Reconnected to previously running process")));
    assert!(logs.iter().any(|entry| entry.text.contains("Terminal session re-attached")));
    drop(logs);

    // Check that PID file was written
    let pid_file = std::env::temp_dir().join("launcher_test_attach.pid");
    assert!(pid_file.exists());
    let _ = std::fs::remove_file(&pid_file);
}
