//! Derive the job label and reconciliation probe from Docker arguments.

use super::*;

impl JobDetails {
    pub(in crate::docker) fn new(label: String, probe: Probe) -> Self {
        Self { label, probe }
    }

    pub(super) fn from_args(operation: &str, args: &[&str]) -> Self {
        let child = args.first().copied().unwrap_or("");
        let operands = args
            .iter()
            .position(|arg| *arg == "--")
            .map_or(&[][..], |index| &args[index + 1..]);
        let operand = |index: usize| operands.get(index).copied().unwrap_or("");
        let named = |flag| {
            args.windows(2)
                .find(|pair| pair[0] == flag)
                .map_or("", |pair| pair[1])
        };
        let (label, subject, probe) = match (operation, child) {
            ("container", "create") => {
                let name = named("--name");
                ("Create container", name, Probe::ContainerName(name.into()))
            }
            ("container", action) if crate::docker::valid_container_id(operand(0)) => {
                let verb = match action {
                    "start" => "Start container",
                    "stop" => "Stop container",
                    "restart" => "Restart container",
                    "pause" => "Pause container",
                    "unpause" => "Unpause container",
                    "rename" => "Rename container",
                    "rm" => "Remove container",
                    _ => "Container operation",
                };
                let id = operand(0);
                (verb, &id[..12], Probe::Container(id.into()))
            }
            ("image", action @ ("pull" | "push" | "tag" | "rm")) => {
                let verb = match action {
                    "pull" => "Pull image",
                    "push" => "Push image",
                    "tag" => "Tag image",
                    _ => "Remove image",
                };
                let reference = operand(if action == "tag" { 1 } else { 0 });
                (verb, reference, Probe::Image(reference.into()))
            }
            ("volume", action @ ("create" | "rm")) => {
                let name = operand(0);
                (
                    if action == "create" {
                        "Create volume"
                    } else {
                        "Remove volume"
                    },
                    name,
                    Probe::Volume(name.into()),
                )
            }
            ("network", action @ ("create" | "rm" | "connect" | "disconnect")) => {
                let name = operand(0);
                let verb = match action {
                    "create" => "Create network",
                    "rm" => "Remove network",
                    "connect" => "Connect container to network",
                    _ => "Disconnect container from network",
                };
                let probe = match action {
                    "create" => Probe::NetworkName(name.into()),
                    "rm" => Probe::Network(name.into()),
                    _ => Probe::NetworkAttachment {
                        network: name.into(),
                        container: operand(1).into(),
                    },
                };
                (verb, name, probe)
            }
            ("buildx", "prune") => ("Prune build cache", named("--filter"), Probe::Engine),
            ("login", _) => ("Registry login", operand(0), Probe::Engine),
            _ => (operation, "", Probe::Engine),
        };
        let subject = subject
            .chars()
            .filter(|ch| !ch.is_control())
            .take(180)
            .collect::<String>();
        Self::new(
            if subject.is_empty() {
                label.to_owned()
            } else {
                format!("{label} · {subject}")
            },
            probe,
        )
    }
}
