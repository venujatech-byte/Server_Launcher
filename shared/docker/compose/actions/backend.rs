//! Build reviewed Compose commands and recheck scope before dispatch.

use super::*;
use crate::docker::compose::effective_config_digest;
use std::time::Duration;

pub(super) fn docker(
    engine: &Engine,
    project: &Project,
    action: Action,
    options: &Options,
) -> crate::docker::DockerCommand {
    let mut docker = project.docker(engine, action.command());
    if action == Action::Up {
        docker = docker.args(["--detach", "--remove-orphans=false"]);
    }
    if action == Action::Down {
        docker = docker
            .arg(if options.volumes {
                "--volumes=true"
            } else {
                "--volumes=false"
            })
            .arg(if options.orphans {
                "--remove-orphans=true"
            } else {
                "--remove-orphans=false"
            });
    }
    docker
}

pub(super) fn enqueue(engine: &Engine, queue: &mut JobQueue, confirm: &Confirm) -> Result<Job, String> {
    let Some(Ok(reviewed)) = &confirm.result else {
        return Err("Review project identity before proceeding.".into());
    };
    let reviewed = reviewed.clone();
    // Gate local admission before preparing an elevated input helper.
    let command = || compose_command(
        engine,
        docker(engine, &confirm.project, confirm.action, &confirm.options),
    );
    let target = engine.clone();
    let project = confirm.project.clone();
    let action = confirm.action;
    let remove_volumes = confirm.options.volumes;
    let effective_digest = confirm.effective_digest;
    let check: crate::docker::jobs::Preflight = Box::new(move |cancel| {
        let current = footprint(&target, &project, cancel)?;
        if current != reviewed {
            return Err(
                "The project’s resources changed. Refresh and review the action again.".into(),
            );
        }
        match action {
            Action::Down => verify_managed_assets(&target, &project, &current, remove_volumes, cancel)?,
            Action::Up => verify_managed_assets(&target, &project, &current, true, cancel)?,
            _ => {}
        }
        if effective_config_digest(&target, &project, cancel)? != effective_digest {
            return Err(
                "The effective Compose config changed. Review it again before running this action."
                    .into(),
            );
        }
        Ok(())
    });
    queue
        .submit_compose(
            engine,
            command,
            &format!("Compose {}", action.presentation().0),
            &confirm.project,
            Duration::from_secs(
                if matches!(action, Action::Build | Action::Pull | Action::Up) {
                    1200
                } else {
                    180
                },
            ),
            check,
        )
        .map_err(|error| error.to_string())
}
