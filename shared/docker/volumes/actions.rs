//! Recheck the selected volume and submit the approved mutation.

use super::*;

pub(super) fn submit(engine: &Engine, queue: &mut JobQueue, form: &Form) -> Result<Job, String> {
    let target = engine.clone();
    let preflight: Preflight;
    let arguments = match form {
        Form::Create(name) => {
            let name = name.trim();
            if !valid_name(name) {
                return Err("Use at least two letters, numbers, dots, underscores, or hyphens. Start with a letter or number.".into());
            }
            let expected = name.to_owned();
            preflight = Box::new(move || {
                let filter = format!("name={expected}");
                let output = target.read(
                    "volume",
                    &["ls", "--filter", &filter, "--format", "{{json .Name}}"],
                )?;
                if parse_json_lines(&output)?
                    .iter()
                    .any(|value| value.as_str() == Some(&expected))
                {
                    return Err(
                        "A volume with this exact name already exists on the selected engine."
                            .into(),
                    );
                }
                Ok(())
            });
            vec!["create", "--driver", "local", "--", name]
        }
        Form::Remove(volume) => {
            let expected = volume.clone();
            preflight = Box::new(move || {
                let current = inspect(target, &expected.name, None)?;
                if !same_identity(&current.volume, &expected) {
                    return Err("This volume changed. Inspect it again before removing it.".into());
                }
                if !current.attachments.is_empty() {
                    return Err(format!(
                        "Removal blocked: the volume is attached to {}.",
                        attachment_names(&current.attachments)
                    ));
                }
                Ok(())
            });
            vec!["rm", "--", &volume.name]
        }
    };
    let engine = match engine {
        Engine::Local(target) => JobEngine::Local(target),
        Engine::Remote(engine) => JobEngine::Ssh(engine),
    };
    queue
        .submit_checked(
            engine,
            "volume",
            &arguments,
            Duration::from_secs(90),
            super::super::jobs::JobOutput::Hidden,
            Some(preflight),
        )
        .map_err(|error| error.to_string())
}

pub(super) fn same_identity(current: &Details, expected: &Details) -> bool {
    current.name == expected.name
        && current.created == expected.created
        && current.driver == expected.driver
        && current.scope == expected.scope
        && current.mountpoint == expected.mountpoint
        && current.compose == expected.compose
}
