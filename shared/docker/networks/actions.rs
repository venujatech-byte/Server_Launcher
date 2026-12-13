//! Recheck the selected network and submit the approved mutation.

use super::*;

pub(super) fn valid_name(name: &str) -> bool {
    name.len() <= 255 && crate::docker::parsers::valid_resource_name(name)
}

pub(super) fn submit(engine: &Engine, queue: &mut JobQueue, form: &Action) -> Result<Job, String> {
    let target = engine.clone();
    let preflight: Preflight;
    let args = match form {
        Action::Create { name } => {
            let name = name.trim();
            if !valid_name(name) {
                return Err("Enter a network name using letters, numbers, dots, underscores, or hyphens. Start with a letter or number.".into());
            }
            if matches!(
                name,
                "bridge" | "host" | "none" | "ingress" | "docker_gwbridge" | "nat"
            ) {
                return Err("Choose a name that does not identify a Docker system network.".into());
            }
            preflight = crate::docker::jobs::unused_name(
                target, "network", name, "A network with this name already exists on the selected engine.",
            );
            vec!["create", "--driver", "bridge", "--", name]
        }
        _ => {
            let (network, operation, container) = match form {
                Action::Remove { network } => (network, "rm", None),
                Action::Connect {
                    network,
                    container: Some((id, _)),
                } => (network, "connect", Some(id)),
                Action::Disconnect {
                    network,
                    container: (id, _),
                } => (network, "disconnect", Some(id)),
                _ => return Err("Select a container first.".into()),
            };
            if !super::super::valid_container_id(&network.id)
                || container.is_some_and(|id| !super::super::valid_container_id(id))
            {
                return Err("The selected network or container ID is invalid.".into());
            }
            if let Some(reason) = network.protected() {
                return Err(reason.into());
            }
            let expected = network.id.clone();
            let selected = container.cloned();
            preflight =
                Box::new(move |cancel| verify_action(&target, &expected, operation, selected.as_deref(), cancel));
            let mut args = vec![operation, "--", &network.id];
            if let Some(id) = container {
                args.push(id);
            }
            args
        }
    };
    queue
        .submit_checked(
            engine.job_engine(),
            "network",
            &args,
            Duration::from_secs(90),
            JobOutput::Redact(Vec::new()),
            Some(preflight),
        )
        .map_err(|error| error.to_string())
}

fn verify_action(
    engine: &Engine,
    id: &str,
    operation: &str,
    selected: Option<&str>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let networks = inspect_networks(engine, &[id.to_owned()], Some(cancel))?;
    let network = networks
        .first()
        .ok_or("The selected network no longer exists.")?;
    if let Some(reason) = network.protected() {
        return Err(reason.into());
    }
    let containers = inspect_containers(engine, Some(cancel))?;
    let attached = attachments(network, &containers);
    if operation == "rm" {
        if !attached.is_empty() {
            return Err(format!(
                "Removal blocked. Attached containers: {}.",
                attached
                    .iter()
                    .map(|row| row.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    } else {
        let id = selected.ok_or("Select a container first.")?;
        let container = containers
            .iter()
            .find(|container| container.id == id)
            .ok_or("The selected container no longer exists.")?;
        let member = attached.iter().any(|row| row.id == id);
        if operation == "connect" && (!container.supports_connect() || member) {
            return Err(
                "The container is already attached or cannot be connected in its current state."
                    .into(),
            );
        }
        if operation == "disconnect" && (!editable_network_state(&container.state) || !member) {
            return Err(
                "The selected container must be attached and in a state that supports disconnecting.".into(),
            );
        }
    }
    Ok(())
}
