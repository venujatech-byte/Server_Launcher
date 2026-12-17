//! Regression tests for safe projection, service identity, and target selection.

use super::*;
use super::projects::{missing_compose, Listed};
use super::{ports::port, review::{verify_status_ids, ServiceStatus}};

#[test]
fn compose_file_and_config_requests_require_a_reachable_engine() {
    use super::dialog_project::blocked_request;
    let busy = "A request is running.";
    assert!(blocked_request(false, false, busy).is_none());
    assert_eq!(blocked_request(false, true, busy), Some(busy));
    assert_eq!(blocked_request(true, false, busy), Some("Wait for the engine connection."));
    assert_eq!(blocked_request(true, true, busy), Some("Wait for the engine connection."));
}

#[test]
fn missing_compose_requires_a_cli_diagnostic() {
    assert!(missing_compose("docker: unknown command: docker compose\n\nRun 'docker --help'"));
    assert!(missing_compose("docker: 'compose' is not a docker command."));
    assert!(!missing_compose("SSH unavailable: probe exceeded its deadline"));
    assert!(!missing_compose("Permission denied accessing the Docker socket."));
}

#[test]
fn review_projects_only_safe_fields() {
    let model = json!({
        "services": {
            "app": {
                "image": "nginx:alpine",
                "environment": {"PASSWORD": "never-display"},
                "build": {"args": {"TOKEN": "never-display"}},
                "command": "never-display",
                "ports": [{"target": 80, "published": "8080", "host_ip": "127.0.0.1"}]
            }
        },
        "volumes": {"cache": {"driver_opts": {"secret": "never-display"}}},
        "networks": {"public": {}}
    });
    let review = Review::from_model(&model);
    assert!(!review.config.contains("never-display"));
    assert!(review.config.contains("[redacted]"));
    assert!(review.config.contains("cache"));
    assert_eq!(review.summary, [Some(1); 4]);
    assert_eq!(review.services[0].ports[0].public, Some(false));
    assert_eq!(review.public_ports, Some(false));
    assert_eq!(review.services[0].port_caption, "8080 → 80/tcp · Loopback only");
    assert_eq!(review.services[0].port_tooltip, review.services[0].port_caption);
    assert_eq!(
        port(&json!({"target": 80, "published": "8080"}))
            .unwrap()
            .public,
        Some(true)
    );
}

#[test]
fn compose_review_shows_port_ranges_and_dynamic_bind_addresses() {
    let review = Review::from_model(&json!({
        "services": { "app": { "image": "nginx:alpine", "ports": [
            {"target": 80, "published": "8000-8009"},
            {"target": 81, "host_ip": "127.0.0.1"},
            {"target": 82},
            {"target": 83, "published": "0", "host_ip": "::1", "protocol": "udp"},
            "${BIND_HOST}:${APP_PORT}:84"
        ] } }
    }));
    assert_eq!(review.service_names, "app");
    assert_eq!(review.port_count, 5);
    assert_eq!(review.public_ports, Some(true));
    let ports = &review.services[0].ports;
    assert_eq!(
        ports
            .iter()
            .map(|port| (port.label.as_str(), port.public))
            .collect::<Vec<_>>(),
        [
            ("0.0.0.0:8000-8009 → 80/tcp", Some(true)),
            ("Dynamic host port on 127.0.0.1 → 81/tcp", Some(false)),
            ("Dynamic host port on 0.0.0.0 → 82/tcp", Some(true)),
            ("Dynamic host port on [::1] → 83/udp", Some(false)),
            ("Unresolved port mapping", None),
        ]
    );
    assert!(review.config.contains("Unresolved port mapping"));
    assert!(!review.config.contains("BIND_HOST"));
}

#[test]
fn compose_review_uses_only_identity_checked_service_status() {
    let mut review = Review::from_model(&json!({
        "services": { "app": { "image": "nginx:alpine" } }
    }));
    let id = "a".repeat(64);
    let rows = vec![ServiceStatus {
        id: id.clone(),
        service: "app".into(),
        state: "running".into(),
    }];
    assert!(verify_status_ids(&rows, ["b".repeat(64)].into()).is_err());
    assert!(review.services[0].status.is_none());
    verify_status_ids(&rows, [id].into()).unwrap();
    review.set_service_status(&rows);
    assert_eq!(review.services[0].status, Some((1, 1)));
    assert_eq!(review.container_counts, Some((1, 1)));
    let mut rows = rows;
    rows.push(ServiceStatus { id: "b".repeat(64), service: "app".into(), state: "exited".into() });
    review.set_service_status(&rows);
    assert_eq!(review.services[0].status, Some((1, 2)));
    review.set_service_status(&[]);
    assert_eq!(review.services[0].status, Some((0, 0)));
}

#[test]
fn compose_list_accepts_array_and_line_formats() {
    let item = r#"{"Name":"fixture","Status":"running(1)","ConfigFiles":"/tmp/compose.yaml"}"#;
    assert_eq!(rows::<Listed>(item).unwrap().len(), 1);
    let duplicate = item.replace("\"Name\":", "\"Name\":\"other\",\"Name\":");
    assert!(rows::<Listed>(&duplicate).is_err());
    assert!(rows::<Listed>(&format!("[{duplicate}]")).is_err());
    assert_eq!(
        rows::<Listed>(&format!("[{item}]")).unwrap()[0].name,
        "fixture"
    );
}

#[test]
fn compose_command_pins_explicit_file_directory_and_project() {
    let engine = Engine::Local(super::super::EngineTarget::new("default").unwrap());
    let project = Project {
        name: "test".into(),
        directory: "/tmp/my project".into(),
        files: vec!["/tmp/my project/compose.yaml".into()],
    };
    assert_eq!(
        project.docker(&engine, "config").argv(),
        [
            "--context",
            "default",
            "compose",
            "--project-directory",
            "/tmp/my project",
            "-p",
            "test",
            "-f",
            "/tmp/my project/compose.yaml",
            "config"
        ]
    );
}

#[test]
fn hiding_compose_discards_pending_reads_and_keeps_the_last_snapshot() {
    let (send, receiver) = std::sync::mpsc::channel();
    let (review, pending_review) = std::sync::mpsc::channel();
    let (validation, pending_validation) = std::sync::mpsc::channel();
    let mut compose = Compose {
        list_request: Some(PendingRead::from_receiver(receiver)),
        pending_review: Some(PendingRead::from_receiver(pending_review)),
        pending_validation: Some(PendingRead::from_receiver(pending_validation)),
        list_at: Some((Instant::now(), 0)),
        list_loaded: true,
        ..Default::default()
    };
    compose.pause_reads();
    assert!(send.send(Err("fixture".into())).is_err());
    assert!(review.send(Err("fixture".into())).is_err());
    assert!(validation.send(Ok(())).is_err());
    assert!(compose.resume_review);
    assert!(compose.list_at.is_none());
    assert!(compose.list_loaded);
}

#[test]
fn canceled_compose_listing_stops_before_querying_the_engine() {
    let engine = Engine::Local(crate::docker::EngineTarget::new("fixture").unwrap());
    let canceled = std::sync::atomic::AtomicBool::new(true);
    assert!(matches!(list(engine, &canceled), Err(error) if error == "Compose read canceled."));
}

#[test]
fn compose_project_filter_deduplicates_opened_projects_on_the_current_target() {
    let target = |context| Engine::Local(crate::docker::EngineTarget::new(context).unwrap()).job_target();
    let project = |name: &str| Project {
        name: name.into(),
        directory: format!("/srv/{name}"),
        files: vec![format!("/srv/{name}/compose.yaml")],
    };
    let local = target("fixture");
    let listed = project("listed");
    let mut compose = Compose {
        rows: vec![ProjectRow { project: listed.clone(), status: "running".into(), running: true }],
        opened: vec![
            (local.clone(), listed),
            (local.clone(), project("opened")),
            (target("other"), project("elsewhere")),
        ],
        ..Default::default()
    };
    compose.filter_projects(&local);
    assert_eq!(compose.visible.rows, [0, 2]);
    compose.filter = Filter::Running;
    compose.filter_projects(&local);
    assert_eq!(compose.visible.rows, [0]);
    compose.search = " OPENED ".into();
    compose.filter = Filter::All;
    compose.filter_projects(&local);
    assert_eq!(compose.visible.rows, [2]);
}

#[test]
fn compose_row_identity_distinguishes_same_name_projects() {
    let project = Project {
        name: "fixture".into(),
        directory: "/srv/fixture".into(),
        files: vec!["/srv/fixture/first.yaml".into()],
    };
    let mut other = project.clone();
    other.files = vec!["/srv/fixture/second.yaml".into()];
    let list = egui::Id::new("compose-projects");
    assert_ne!(list.with(&project), list.with(&other));
}

#[test]
fn project_totals_require_status_and_include_containers_from_removed_services() {
    let mut review = Review::from_model(&json!({"services": {}}));
    assert_eq!(review.container_counts, None);
    review.set_service_status(&[ServiceStatus {
        id: "b".repeat(64),
        service: "old".into(),
        state: "running".into(),
    }]);
    assert_eq!(review.container_counts, Some((1, 1)));
    review.set_service_status(&[]);
    assert_eq!(review.container_counts, Some((0, 0)));
}

#[test]
fn dockerize_stack_opens_review_without_dispatching_or_inventing_a_file() {
    let engine = Engine::Local(crate::docker::EngineTarget::new("fixture").unwrap());
    let mut view = Compose::default();
    view.review_folder(&engine, "MyApp".into(), "compose.yml");
    let editor = view.editor.as_ref().unwrap();
    assert!(!editor.create);
    assert_eq!(editor.name, "myapp");
    assert_eq!(Path::new(&editor.files), Path::new("MyApp").join("compose.yml"));
    assert!(view.pending_create.is_none() && view.pending_review.is_none());
    view.review_folder(&engine, "other".into(), "");
    assert!(view.editor.unwrap().files.is_empty());
}
