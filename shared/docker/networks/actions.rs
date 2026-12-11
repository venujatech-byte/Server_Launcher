//! Recheck the selected network and submit the approved mutation.

use super::*;

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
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
            let requested = name.to_owned();
            preflight = Box::new(move || {
                let filter = format!("name={requested}");
                let output = target.read(
                    "network",
                    &["ls", "--filter", &filter, "--format", "{{json .Name}}"],
                )?;
                if parse_json_lines(&output)?
                    .iter()
                    .any(|name| name.as_str() == Some(&requested))
                {
                    return Err(
                        "A network with this name already exists on the selected engine.".into(),
                    );
                }
                Ok(())
            });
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
                Box::new(move || verify_action(&target, &expected, operation, selected.as_deref()));
            let mut args = vec![operation, "--", &network.id];
            if let Some(id) = container {
                args.push(id);
            }
            args
        }
    };
    queue
        .submit_checked(
            match engine {
                Engine::Local(target) => JobEngine::Local(target),
                Engine::Remote(engine) => JobEngine::Ssh(engine),
            },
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
) -> Result<(), String> {
    let networks = inspect_networks(engine, &[id.to_owned()], None)?;
    let network = networks
        .first()
        .ok_or("The selected network no longer exists.")?;
    if let Some(reason) = network.protected() {
        return Err(reason.into());
    }
    let containers = inspect_containers(engine, None)?;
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
