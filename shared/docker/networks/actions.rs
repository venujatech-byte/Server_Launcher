//! Review resource changes and recheck the target before dispatch.

use super::*;

impl Networks {
    pub(super) fn confirm(
        &mut self,
        ui: &Ui,
        engine: &Engine,
        engine_name: &str,
        queue: &mut JobQueue,
        blocked: bool,
    ) {
        let Some(form) = &mut self.form else { return };
        let title = form.title();
        let mut close = false;
        let mut submitted = None;
        page::dialog(ui.ctx(), "docker-network-confirm", title)
            .show(ui.ctx(), |ui| {
                page::dialog_style(ui);
                ui.label(engine_name);
                let ready = match form {
                    Action::Create { name } => {
                        ui.label("Name");
                        ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text("application-network")
                                .char_limit(255),
                        );
                        ui.label("Driver: bridge. Docker assigns the subnet and gateway.");
                        true
                    }
                    Action::Remove { network } => {
                        ui.label(RichText::new(&network.name).strong());
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Removing this network deletes its configuration.",
                        );
                        true
                    }
                    Action::Connect { network, container } => {
                        ui.label(RichText::new(&network.name).strong());
                        let candidates = self
                            .inventory
                            .as_ref()
                            .and_then(|inventory| inventory.containers.as_ref().ok());
                        let live = candidates.map_or(&[][..], Vec::as_slice);
                        let attached = attachments(network, live);
                        let attached_ids =
                            attached.iter().map(|row| row.id).collect::<HashSet<_>>();
                        egui::ComboBox::from_id_salt("network-connect-container")
                            .selected_text(
                                container
                                    .as_ref()
                                    .map_or("Select a container", |(_, name)| name.as_str()),
                            )
                            .show_ui(ui, |ui| {
                                for row in live.iter().filter(|row| {
                                    row.supports_connect()
                                        && !attached_ids.contains(row.id.as_str())
                                }) {
                                    let name = row.name.trim_start_matches('/');
                                    ui.selectable_value(
                                        container,
                                        Some((row.id.clone(), name.into())),
                                        format!("{name} · {}", row.state),
                                    );
                                }
                            });
                        container.is_some()
                    }
                    Action::Disconnect {
                        network,
                        container: (_, name),
                    } => {
                        ui.label(RichText::new(format!("{name} · {}", network.name)).strong());
                        ui.colored_label(
                            page::theme(ui).warning,
                            "Disconnecting can interrupt traffic to this container.",
                        );
                        true
                    }
                };
                if let Some(error) = &self.form_error {
                    ui.colored_label(page::theme(ui).danger, error);
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(ready && !blocked, if matches!(form, Action::Create { .. }) {
                            page::primary(ui, title)
                        } else {
                            egui::Button::new(title)
                        })
                        .on_disabled_hover_text(
                            "Select an eligible container and wait for the engine connection.",
                        )
                        .clicked()
                    {
                        match submit(engine, queue, form) {
                            Ok(job) => {
                                submitted = Some(job);
                                close = true;
                            }
                            Err(error) => self.form_error = Some(error),
                        }
                    }
                });
            });
        if let Some(job) = submitted {
            self.records.push(Record {
                job,
                prior: JobState::Queued,
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if close {
            self.close_form();
        }
    }
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

fn submit(engine: &Engine, queue: &mut JobQueue, form: &Action) -> Result<Job, String> {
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
    let networks = inspect_networks(engine, &[id.to_owned()])?;
    let network = networks
        .first()
        .ok_or("The selected network no longer exists.")?;
    if let Some(reason) = network.protected() {
        return Err(reason.into());
    }
    let containers = inspect_containers(engine)?;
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
