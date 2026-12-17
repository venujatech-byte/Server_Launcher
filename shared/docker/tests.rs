//! Transport contract tests, context validation, and formatted output parsing.

use super::*;
use super::discovery::windows_desktop_context;
use super::ssh_engine::{remote_context_command, split_remote_discovery};

#[test]
fn excessive_inventory_has_the_same_docker_error_on_local_and_ssh_targets() {
    let too_large = || std::io::Error::from(std::io::ErrorKind::FileTooLarge);
    let local = discovery::local_capture_failure(too_large());
    assert_eq!(ssh_engine::remote_capture_failure(too_large(), false), SshDockerFailure::Docker(local));
}

#[test]
fn docker_timeouts_distinguish_a_started_remote_read_and_allow_more_time_for_inventory() {
    let timeout = || std::io::Error::from(std::io::ErrorKind::TimedOut);
    assert_eq!(ssh_engine::remote_capture_failure(timeout(), false), SshDockerFailure::StartupTimeout);
    assert!(matches!(ssh_engine::remote_capture_failure(timeout(), true), SshDockerFailure::ReadTimeout));
    assert!(discovery::probe_budget("ps", &["--all"]) > discovery::probe_budget("info", &[]));
}
#[cfg(unix)]
use super::ssh_engine::ssh_query_command;

#[test]
fn desktop_contexts_accept_only_recognized_local_pipes() {
    assert!(windows_desktop_context("desktop-linux", "npipe:////./pipe/dockerDesktopLinuxEngine"));
    assert!(windows_desktop_context("desktop-windows", "npipe:////./pipe/dockerDesktopWindowsEngine"));
    assert!(!windows_desktop_context("default", "tcp://example.com:2375"));
    assert!(!windows_desktop_context("default", "npipe:////./pipe/dockerDesktopLinuxEngine"));
    assert!(!windows_desktop_context("other", "npipe:////./pipe/docker_engine"));
    assert!(engine_block_reason("linux").is_none());
    assert!(engine_block_reason("windows")
        .unwrap()
        .contains("Switch to Linux containers"));
    assert!(engine_block_reason("").is_some());
}

#[test]
fn command_uses_explicit_context_and_quotes_each_argument() {
    let target = EngineTarget::new("dev box").unwrap();
    let command = DockerCommand::new(&target, "run")
        .arg("--name")
        .arg("it's fine");
    assert_eq!(
        command.argv(),
        ["--context", "dev box", "run", "--name", "it's fine"]
    );
    assert_eq!(
        command.to_posix_shell(),
        "'docker' '--context' 'dev box' 'run' '--name' 'it'\\''s fine'"
    );
}

#[test]
fn command_clears_ambient_target_overrides() {
    let target = EngineTarget::new("desktop-linux").unwrap();
    let command = DockerCommand::new(&target, "info").to_command();
    assert!(CLEARED_DOCKER_ENV.contains(&"BUILDKIT_HOST"));
    for name in CLEARED_DOCKER_ENV {
        assert!(command
            .get_envs()
            .any(|(key, value)| { key == name && value.is_none() }));
    }
}

#[test]
fn output_is_bounded() {
    assert_eq!(bound_output(b"abcdef", 3), b"abc");
    assert_eq!(bound_output(b"abc", 8), b"abc");
}

#[test]
fn typed_inventory_rows_skip_whitespace_and_report_partial_records() {
    let mut rows = parsers::json_rows::<String>("  \r\n\"listed\"\r\n\"partial");
    assert_eq!(rows.next().unwrap().unwrap(), "listed");
    assert!(rows.next().unwrap().is_err());
    assert!(rows.next().is_none());
}

#[test]
fn attachment_verifier_rejects_duplicate_missing_and_unrequested_rows() {
    let check = |output, ids: &[&str]| {
        parsers::verified_rows(parsers::json_rows::<String>(output), ids, String::as_str, "mismatch")
    };
    assert_eq!(check("\"b\"\n\"a\"\n", &["a", "b"]).unwrap(), ["b", "a"]);
    assert!(check("\"a\"\n\"a\"\n", &["a"]).is_err());
    assert!(check("\"a\"\n", &["a", "a"]).is_err());
    assert!(check("\"b\"\n", &["a"]).is_err());
    assert!(check("", &["a"]).is_err());
}

#[test]
fn a_malformed_name_list_cannot_confirm_availability() {
    for kind in ["volume", "network"] {
        let parse = |output: &str| parsers::resource_names(output, kind).collect::<Result<Vec<_>, _>>();
        assert!(parse("").unwrap().is_empty());
        assert_eq!(parse(r#""data-backup""#).unwrap(), ["data-backup"]);
        for bad in ["null", "{}", r#"" ""#, r#""bad\nname""#, "partial"] {
            assert!(parse(&format!("\"other\"\n{bad}")).is_err());
        }
    }
}

#[test]
fn resource_lists_require_full_lowercase_hexadecimal_ids() {
    let upper = "A".repeat(64);
    assert!(parsers::resource_ids(&serde_json::to_string(&upper).unwrap()).is_err());
    let id = "a".repeat(64);
    assert_eq!(parsers::resource_ids(&format!("\"{id}\"\n")).unwrap(), [id]);
    for invalid in ["12", "\"--force\"", "\"abc\"", "\"\u{ff41}bc\""] {
        assert!(parsers::resource_ids(invalid).is_err());
    }
}

#[test]
fn resource_ids_reject_duplicates_across_inspection_batches() {
    let mut rows: String = (0..64).map(|id| format!("\"{id:064x}\"\n")).collect();
    assert_eq!(parsers::resource_ids(&rows).unwrap().len(), 64);
    rows.push_str(&format!("\"{:064x}\"\n", 0));
    assert!(parsers::resource_ids(&rows).is_err());
}

#[test]
fn parses_json_lines_and_inspect_shapes() {
    assert_eq!(
        parse_json_lines("{\"a\":1}\n\n{\"b\":2}\n").unwrap().len(),
        2
    );
    assert_eq!(parse_inspect("{\"Id\":\"abc\"}").unwrap().len(), 1);
    assert_eq!(parse_inspect("[]").unwrap().len(), 0);
    assert!(parse_json_lines("not json").is_err());
    assert!(parse_inspect("null").is_err());
}

#[test]
fn single_inspect_requires_exactly_one_object() {
    use super::parsers::single_inspect;
    for response in [r#"{"Id":"other"}"#, "{}"] {
        assert!(single_inspect(response, Some("abc")).is_err());
    }
    assert!(single_inspect(r#"{"Id":"abc"}"#, None).is_ok());
    assert_eq!(single_inspect(r#"{"Id":"abc"}"#, Some("abc")).unwrap()["Id"], "abc");
    for output in ["[]", "[{},{}]", "[null]", "{}\n{}"] {
        assert!(single_inspect(output, None).is_err(), "{output}");
    }
}

#[test]
fn parses_formatted_bytes_without_losing_raw_value() {
    assert_eq!(
        parse_formatted_bytes("1.5kB"),
        FormattedValue {
            raw: "1.5kB".into(),
            value: Some(1500)
        }
    );
    assert_eq!(parse_formatted_bytes("2.352MiB").value, Some(2_466_250));
    for (unit, bytes) in [(" Bytes", 1), ("KB", 1000), ("kiB", 1024), ("PB", 1000_u64.pow(5)), ("PiB", 1024_u64.pow(5))] {
        assert_eq!(parse_formatted_bytes(format!("1{unit}")).value, Some(bytes));
    }
    assert_eq!(parse_formatted_bytes("539kB / 606kB").value, None);
    for invalid in ["unknown", "1.MB", "1..5MB", ".5MB", "MB", "18446744073709551616B"] {
        assert_eq!(parse_formatted_bytes(invalid).value, None, "{invalid}");
    }
}

#[test]
fn parses_percent_values_defensively() {
    assert_eq!(
        parse_formatted_percent("0.03%"),
        FormattedValue {
            raw: "0.03%".into(),
            value: Some(0.03)
        }
    );
    assert_eq!(parse_formatted_percent("not available").value, None);
    assert_eq!(parse_formatted_percent("NaN%").value, None);
}

#[test]
fn classifies_probe_failures_without_hiding_permissions() {
    assert_eq!(
        classify_probe_failure("permission denied while connecting to docker.sock"),
        ProbeFailure::PermissionDenied(
            "permission denied while connecting to docker.sock".into()
        )
    );
    assert!(matches!(
        classify_probe_failure("Cannot connect to the Docker daemon"),
        ProbeFailure::DaemonUnavailable(_)
    ));
    assert!(matches!(
        classify_probe_failure("unsupported command"),
        ProbeFailure::CommandFailed(_)
    ));
}

#[test]
fn docker_transport_reuses_saved_ssh_target_and_host_key_policy() {
    let mut host = crate::remote::parse_ssh_config_str(
        "Host docker\n HostName 192.0.2.4\n User deploy\n Port 2222\n IdentityFile ~/.ssh/docker_key\n",
        std::path::Path::new("/home/testuser"),
    )
    .remove(0);
    host.strict_host_key = true;
    let command = crate::docker::ssh_engine::build_docker_binary_ssh_command(&host, &remote_context_command());
    let args = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert!(args.windows(2).any(|pair| pair == ["-p", "2222"]));
    assert!(args
        .windows(2)
        .any(|pair| pair == ["-i", "/home/testuser/.ssh/docker_key"]));
    assert!(args.iter().any(|arg| arg == "-T"));
    assert!(args.iter().any(|arg| arg == "StrictHostKeyChecking=yes"));
    assert!(args.iter().any(|arg| arg == "deploy@192.0.2.4"));
    assert!(args
        .last()
        .unwrap()
        .contains("unset DOCKER_HOST DOCKER_CONTEXT"));
}

#[cfg(unix)]
#[test]
fn shared_ssh_queries_keep_host_policy_and_use_the_private_socket() {
    let mut host = crate::remote::parse_ssh_config_str(
        "Host docker\n HostName 192.0.2.4\n User deploy\n Port 2222\n",
        std::path::Path::new("/home/testuser"),
    )
    .remove(0);
    host.strict_host_key = true;
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("ssh");
    let request = remote_context_command();
    let command = ssh_query_command(&host, &request, Some(&socket));
    let args = command.get_args().collect::<Vec<_>>();
    let target = args.iter().position(|&arg| arg == "deploy@192.0.2.4").unwrap();
    assert!(args[..target].contains(&std::ffi::OsStr::new("ControlMaster=auto")));
    assert!(args[..target].contains(&std::ffi::OsStr::new("ControlPersist=120s")));
    assert!(args[..target].contains(&std::ffi::OsStr::new("StrictHostKeyChecking=yes")));
    assert!(args[..target].windows(2).any(|pair| pair == ["-S".as_ref(), socket.as_os_str()]));
    assert_eq!(args[target + 1], request.as_str());
}

#[test]
fn combined_ssh_discovery_splits_and_pins_the_reported_socket() {
    let request = remote_context_command();
    assert!(request.contains("docker context inspect --format"));
    assert!(request.contains(r#"docker --host "$endpoint" version --format"#));
    let output = b"unix:///run/user/1000/docker.sock\n{\"OSType\":\"linux\"}\n";
    let (target, start) = split_remote_discovery(output).unwrap();
    assert_eq!(target.context(), "unix:///run/user/1000/docker.sock");
    assert_eq!(DockerCommand::new(&target, "info").argv()[..2],
        ["--host", "unix:///run/user/1000/docker.sock"]);
    assert_eq!(&output[start..], b"{\"OSType\":\"linux\"}\n");
    // A permission error can produce a socket line without a status object.
    assert!(split_remote_discovery(b"unix:///var/run/docker.sock\n").is_some());
}

#[test]
fn rejects_remote_contexts_that_point_at_other_engines() {
    assert!(split_remote_discovery(b"ssh://other-host\n").is_none());
    assert!(split_remote_discovery(b"tcp://example:2376\n").is_none());
    assert!(split_remote_discovery(b"unix:///\n").is_none());
}

#[test]
fn docker_connection_identity_includes_authentication_settings() {
    let host = crate::remote::parse_ssh_config_str(
        "Host fixture\n HostName example.invalid\n User deploy\n Port 2222\n",
        std::path::Path::new("/home/testuser"),
    ).remove(0);
    let mut edited = host.clone();
    edited.strict_host_key = !host.strict_host_key;
    assert_eq!(crate::ssh_credentials::binding(&host), crate::ssh_credentials::binding(&edited));
    assert_ne!(ssh_engine::profile_binding(&host), ssh_engine::profile_binding(&edited));
    edited = host.clone();
    edited.key_path = "other identity".into();
    assert_ne!(ssh_engine::profile_binding(&host), ssh_engine::profile_binding(&edited));
    edited = host.clone();
    edited.password = "fixture only".into();
    assert_ne!(ssh_engine::profile_binding(&host), ssh_engine::profile_binding(&edited));
}

#[test]
fn remote_commands_clear_docker_overrides_before_running() {
    let target = EngineTarget::new("selected").unwrap();
    let command = DockerCommand::new(&target, "info");
    let shell = remote_docker_command(&command);
    assert!(shell.starts_with(&format!("unset {}; exec ", CLEARED_DOCKER_ENV.join(" "))));
    assert!(shell.contains("'--context' 'selected'"));
}
