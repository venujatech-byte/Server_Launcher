//! Decode bounded Docker event records and identify affected resource types.

use std::io::{self, BufRead};

#[derive(Debug, PartialEq)]
pub(super) enum Event {
    Timed(u64, Resource),
    Gap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Resource {
    Container,
    ContainerMembership,
    ContainerState,
    Image,
    Volume,
    Network,
    NetworkAttachment,
    VolumeAttachment,
    Ignored,
    Unknown,
}

pub(super) fn next_event(reader: &mut impl BufRead) -> io::Result<Option<Event>> {
    let mut line = Vec::new();
    while crate::docker::parsers::bounded_line(reader, 64 * 1024, &mut line)? {
        if line.is_empty() {
            return Ok(Some(Event::Gap));
        }
        if !line.iter().all(u8::is_ascii_whitespace) {
            return Ok(Some(parse_event(&line).unwrap_or(Event::Gap)));
        }
    }
    Ok(None)
}

pub(super) fn parse_event(line: &[u8]) -> Option<Event> {
    // Ignore Actor attributes, including arbitrary labels, without building a JSON tree.
    #[derive(serde::Deserialize)]
    struct Record {
        #[serde(rename = "timeNano")]
        time: std::num::NonZeroU64,
        #[serde(rename = "Type")]
        kind: Option<String>,
        #[serde(rename = "Action")]
        action: Option<String>,
    }
    let event: Record = serde_json::from_slice(line).ok()?;
    let resource = match (event.kind.as_deref(), event.action.as_deref()) {
        (Some("container"), Some("create" | "destroy" | "rename")) => Resource::ContainerMembership,
        (Some("container"), Some("start" | "stop" | "die" | "pause" | "unpause" | "restart" | "kill" | "oom")) => Resource::ContainerState,
        (Some("container"), Some(action)) if action.starts_with("exec_") || matches!(action, "attach" | "detach" | "top") => Resource::Ignored,
        (Some("container"), _) => Resource::Container,
        (Some("image"), _) => Resource::Image,
        (Some("volume"), Some("mount" | "unmount")) => Resource::VolumeAttachment,
        (Some("volume"), _) => Resource::Volume,
        (Some("network"), Some("connect" | "disconnect")) => Resource::NetworkAttachment,
        (Some("network"), _) => Resource::Network,
        _ => Resource::Unknown,
    };
    Some(Event::Timed(event.time.get(), resource))
}
