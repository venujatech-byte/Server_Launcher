//! Check event stream recovery, cancellation and inventory invalidation.

use super::*;
use super::record::parse_event;

#[cfg(unix)]
#[test]
fn reader_start_failure_reaps_the_event_process() {
    use std::{io, os::unix::process::CommandExt, process::Stdio};
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn()
        .unwrap();
    let result = crate::docker::engine::start_reader::<Event>(&mut child, 32, |_, _| Err(io::Error::other("reader unavailable")));
    assert!(matches!(result, Err(error) if error.to_string() == "reader unavailable"));
    assert!(child.try_wait().unwrap().is_some());
}

#[test]
fn dropped_subscription_can_cancel_verification_before_launch() {
    let engine = Engine::Local(crate::docker::EngineTarget::new("default").unwrap());
    let canceled = AtomicBool::new(true);
    assert_eq!(
        engine.read_with_cancel("version", &["--format", "{{with .Server}}{{json .Os}}{{end}}"], Some(&canceled)),
        Err("Docker read canceled.".into())
    );
}

#[test]
fn event_resume_preserves_subsecond_precision() {
    let engine = Engine::Local(crate::docker::EngineTarget::new("default").unwrap());
    let command = event_command(&engine, Some(1234567890));
    assert!(command
        .argv()
        .ends_with(&["--since".into(), "1.234567890".into()]));
    assert_eq!(parse_event(b"invalid"), None);
}

#[test]
fn ambiguous_event_fields_do_not_advance_the_cursor() {
    assert_eq!(parse_event(br#"{"timeNano":2,"timeNano":5}"#), None);
    assert_eq!(parse_event(br#"{"timeNano":0}"#), None);
    assert_eq!(parse_event(br#"{"timeNano":2,"Type":"image","Type":"volume"}"#), None);
    assert_eq!(parse_event(br#"{"timeNano":2,"Type":"image","Actor":{"Attributes":{"label":"x"}}}"#),
        Some(Event::Timed(2, Resource::Image)));
}

#[test]
fn dropped_event_records_signal_a_gap_and_allow_later_events() {
    let input = format!(
        "{{\"timeNano\":123,\"label\":\"{}\"}}\ninvalid\n\n{{\"timeNano\":456}}\n",
        "x".repeat(80 * 1024)
    );
    let mut input = input.as_bytes();
    assert_eq!(next_event(&mut input).unwrap(), Some(Event::Gap));
    assert_eq!(next_event(&mut input).unwrap(), Some(Event::Gap));
    assert_eq!(next_event(&mut input).unwrap(), Some(Event::Timed(456, Resource::Unknown)));
    assert_eq!(next_event(&mut input).unwrap(), None);
}

#[test]
fn engine_probe_and_image_events_have_separate_effects() {
    let mut state = EventState::default();
    state.mark_reachable();
    assert!(state.reachable);
    assert!(!state.live);
    let Some(Event::Timed(_, resource)) = parse_event(br#"{"Type":"image","Action":"pull","timeNano":123}"#) else {
        panic!("missing image event");
    };
    state.apply(resource);
    assert_eq!(state.revision(Inventory::Containers), 1);
    assert_eq!(state.revision(Inventory::Images), 2);
    state.apply(Resource::NetworkAttachment);
    assert_eq!(state.revision(Inventory::Containers), 2);
}

#[test]
fn container_health_and_exec_events_do_not_invalidate_unrelated_inventories() {
    let mut state = EventState::default();
    for action in ["exec_start: sh", "health_status: healthy"] {
        let json = format!(r#"{{"Type":"container","Action":"{action}","timeNano":123}}"#);
        let Some(Event::Timed(_, resource)) = parse_event(json.as_bytes()) else { panic!("event missing") };
        state.apply(resource);
    }
    assert_eq!(state.revision(Inventory::Containers), 1);
    assert_eq!(state.revision(Inventory::Images), 0);
    assert_eq!(state.revision(Inventory::Volumes), 0);
}

#[test]
fn unavailable_event_worker_clears_seeded_reachability() {
    let mut state = EventState { reachable: true, connections: 1, ..Default::default() };
    assert!(state.mark_unreachable());
    assert!(!state.mark_unreachable());
    assert!(!state.reachable && !state.live);
    assert_eq!(state.connections, 1);
}

#[test]
fn first_burst_is_targeted_but_reconnect_refreshes_every_inventory() {
    let engine = Engine::Local(crate::docker::EngineTarget::new("default").unwrap());
    assert!(event_command(&engine, None).argv().ends_with(&["--since".into(), "30s".into()]));
    let mut state = EventState { reachable: true, connections: 1, ..Default::default() };
    let mut cursor = None;
    assert!(state.publish([Event::Timed(4, Resource::Image)], &mut cursor));
    assert_eq!(state.revision(Inventory::Images), 1);
    assert_eq!(state.revision(Inventory::Containers), 0);
    assert!(!state.publish([Event::Timed(3, Resource::Ignored)], &mut cursor));
    assert_eq!(cursor, Some(4));
    state.mark_unreachable();
    assert!(state.publish([Event::Timed(5, Resource::Ignored)], &mut cursor));
    assert_eq!(state.revision(Inventory::Containers), 1);
    assert_eq!(state.revision(Inventory::Images), 2);
    assert!(state.publish([Event::Gap], &mut cursor));
    assert_eq!(cursor, None);
    assert_eq!(state.revision(Inventory::Images), 3);
    let burst = [7, 9, 8].into_iter().map(|time| Event::Timed(time, Resource::Volume));
    assert!(state.publish(burst, &mut cursor));
    assert_eq!(cursor, Some(9));
    assert_eq!(state.revision(Inventory::Images), 3);
}
