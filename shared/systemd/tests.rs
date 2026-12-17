use super::*;
use super::units::{enabled_state, parse_unit_status};

#[test]
fn service_output_drains_bytes_beyond_the_limit() {
    let mut source = std::io::Cursor::new(b"abcd");
    assert_eq!(read_service_output(&mut source, 4).unwrap(), (b"abcd".to_vec(), false));
    source.set_position(0);
    assert_eq!(read_service_output(&mut source, 2).unwrap(), (b"ab".to_vec(), true));
    assert_eq!(source.position(), 4);
}

#[test]
fn authentication_errors_do_not_hide_configuration_failures() {
    assert!(needs_sudo_password("sudo: a password is required"));
    assert!(needs_sudo_password("sudo: 1 incorrect password attempt"));
    assert!(!needs_sudo_password("Unit invalid.service not found"));
    assert!(!needs_sudo_password("SSH: Permission denied (publickey)"));
    assert!(!needs_sudo_password(
        "sudo: user is not in the sudoers file"
    ));
}

#[test]
fn unit_names_and_dropins_cannot_inject_shell_commands_or_paths() {
    for unit in [
        "../test.service",
        "--all",
        "test;reboot.service",
        "bad\nname.service",
    ] {
        assert!(validate_unit_name(unit).is_err(), "{unit}");
    }
    assert!(validate_unit_name(r"app-example\x2dscope.service").is_ok());
    assert!(validate_drop_in("/etc/systemd/system/web.service.d/override.conf").is_ok());
    for path in [
        "/etc/passwd",
        "/etc/systemd/system/x.d/../override.conf",
        "/x.d/test\n.conf",
    ] {
        assert!(validate_drop_in(path).is_err(), "{path}");
    }
    assert!(validate_action("", "daemon-reload").is_ok());
    assert!(validate_action("x.service", "restart; reboot").is_err());
}

#[test]
fn unit_writes_stay_in_configuration_overrides_and_reject_symlinks() {
    assert!(validate_unit_write_path("/etc/systemd/system/app.service", false).is_ok());
    assert!(validate_unit_write_path("~/.config/systemd/user/app.service", true).is_ok());
    for path in ["/usr/lib/systemd/system/app.service", "/etc/passwd", "/etc/systemd/system/../passwd"] {
        assert!(validate_unit_write_path(path, false).is_err(), "{path}");
    }

    let outside = std::env::temp_dir().join(format!("sl-unit-outside-{}.service", std::process::id()));
    fs::write(&outside, "preserve").unwrap();
    assert!(validate_unit_write_path(outside.to_str().unwrap(), false).is_err());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "preserve");
    fs::remove_file(outside).unwrap();

    let directory = std::env::temp_dir().join(format!("sl-unit-link-test-{}", std::process::id()));
    let target = directory.join("target");
    let link = directory.join("link.service");
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    fs::write(&target, "preserve").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(&target, &link).unwrap();
    assert!(validate_regular_unit_file(&link).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "preserve");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn new_service_fields_cannot_inject_additional_directives() {
    let mut def = NewServiceDefinition::default();
    def.description = "description\nExecStart=/bin/false".into();
    assert!(service_unit_name(&def).is_err());
    def.description = "Application".into();
    def.name = "application".into();
    assert_eq!(service_unit_name(&def).unwrap(), "application.service");
}

#[test]
fn remote_paths_expand_on_the_remote_host_and_quote_shell_syntax() {
    assert!(remote_path("relative/path").is_err());
    assert!(remote_path("/tmp/file\nother").is_err());
    assert!(remote_path("~/.config/systemd/user/app.service")
        .unwrap()
        .contains("XDG_CONFIG_HOME"));
    assert_eq!(
        remote_path("/tmp/it's.conf").unwrap(),
        shell_quote("/tmp/it's.conf")
    );
}

#[test]
fn inspection_preserves_inactive_and_unknown_status() {
    let stopped = parse_unit_status(
        "web.service",
        true,
        "LoadState=loaded\nActiveState=inactive\nSubState=dead\n",
    );
    assert!(!stopped.is_active());
    assert_eq!(stopped.sub_state, "dead");
    let absent = parse_unit_status(
        "missing.service",
        false,
        "LoadState=not-found\nActiveState=inactive\n",
    );
    assert_eq!(absent.load_state, "not-found");
    assert!(!absent.is_active());
    assert!(!parse_unit_status("unknown.service", false, "").is_active());
    assert_eq!(enabled_state("enabled-runtime").unwrap(), true);
    assert_eq!(enabled_state("masked").unwrap(), false);
    assert!(enabled_state("").is_err());
}

#[test]
fn test_parse_systemctl_output() {
    let sample_output = r#"
  cron.service               loaded active running Regular background program processing daemon
● failed-app.service         loaded failed failed  My Crashed Application
  docker.service             loaded active running Docker Application Container Engine
"#;
    let services = parse_systemctl_output(sample_output, false);
    assert_eq!(services.len(), 3);
    assert_eq!(services[0].name, "cron.service");
    assert!(services[0].is_active());
    assert!(!services[0].is_failed());

    assert_eq!(services[1].name, "failed-app.service");
    assert!(services[1].is_failed());
    assert!(!services[1].is_active());

    assert_eq!(services[2].name, "docker.service");
    assert_eq!(
        services[2].description,
        "Docker Application Container Engine"
    );
}

#[test]
fn test_generate_service_content() {
    let def = NewServiceDefinition {
        name: "web.service".to_string(),
        description: "Web App".to_string(),
        exec_start: "/usr/bin/node index.js".to_string(),
        working_dir: "/home/user/web".to_string(),
        restart: "always".to_string(),
        is_user: true,
        environment: "PORT=3000".to_string(),
    };

    let content = def.generate_service_content();
    assert!(content.contains("Description=Web App"));
    assert!(content.contains("ExecStart=/usr/bin/node index.js"));
    assert!(content.contains("WorkingDirectory=/home/user/web"));
    assert!(content.contains("Environment=PORT=3000"));
    assert!(content.contains("WantedBy=default.target"));
}

#[test]
fn test_parse_show_files_output() {
    let raw = r#"
FragmentPath=/lib/systemd/system/docker.service
DropInPaths=/etc/systemd/system/docker.service.d/override.conf /etc/systemd/system/docker.service.d/http-proxy.conf
"#;
    let parsed = parse_show_files_output(raw);
    assert_eq!(
        parsed.fragment_path,
        Some("/lib/systemd/system/docker.service".to_string())
    );
    assert_eq!(parsed.drop_in_paths.len(), 2);
    assert_eq!(
        parsed.drop_in_paths[0],
        "/etc/systemd/system/docker.service.d/override.conf"
    );
    assert_eq!(
        parsed.drop_in_paths[1],
        "/etc/systemd/system/docker.service.d/http-proxy.conf"
    );
}

#[test]
fn test_parse_show_dependencies_output() {
    let raw = r#"
Requires=sysinit.target system.slice
Wants=network-online.target
RequiredBy=multi-user.target
WantedBy=
After=sysinit.target basic.target
Before=shutdown.target
Conflicts=shutdown.target
PartOf=
BindsTo=
"#;
    let deps = parse_show_dependencies_output(raw);
    assert_eq!(deps.requires, vec!["sysinit.target", "system.slice"]);
    assert_eq!(deps.wants, vec!["network-online.target"]);
    assert_eq!(deps.required_by, vec!["multi-user.target"]);
    assert_eq!(deps.after, vec!["sysinit.target", "basic.target"]);
    assert_eq!(deps.before, vec!["shutdown.target"]);
    assert_eq!(deps.conflicts, vec!["shutdown.target"]);
}
