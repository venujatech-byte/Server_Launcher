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
            preflight = crate::docker::jobs::unused_name(
                target, "volume", name, "A volume with this exact name already exists on the selected engine.",
            );
            vec!["create", "--driver", "local", "--", name]
        }
        Form::Remove(volume) => {
            let expected = volume.clone();
            preflight = Box::new(move |cancel| {
                let current = inspect(target, &expected.name, Some(cancel))?;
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
    queue
        .submit_checked(
            engine.job_engine(),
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
