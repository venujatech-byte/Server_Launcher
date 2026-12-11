//! Prepare the build on its selected engine and hand off verified images.

use super::*;

impl ProjectReview {
    pub(super) fn prepare_build(
        &mut self,
        ctx: &Context,
        hosts: &[SshRemoteHost],
        recipe: Recipe,
        docker: &mut DockerPage,
    ) -> Result<(), String> {
        self.target_allowed(hosts)?;
        let directory = self.directory.clone();
        let local_source = self.source == "local";
        let host = hosts.iter().find(|host| host.id == self.target).cloned();
        let facts = self.facts.clone().ok_or("Detect the project again.")?;
        let password = docker.sudo_password(host.as_ref());
        let query = docker.ssh_query(host.as_ref());
        self.preparing = Some(ReviewTask::start(ctx, move |cancel| {
            let engine = page::discover_build_engine(host.clone(), password, query, cancel)?;
            builds::BuildxFeatures::probe(&engine, cancel)?;
            if cancel.load(Ordering::Acquire) {
                return Err("Build review canceled.".into());
            }
            let context = if local_source {
                let root = Path::new(&directory);
                let context = Manifest::review_recipe(root, &recipe, cancel)?;
                if dockerize::detect_local(root)? != facts {
                    return Err(
                        "Project metadata changed. Detect the project and review it again.".into(),
                    );
                }
                ReviewedContext::Snapshot(Arc::new(context))
            } else {
                let host = host.as_ref().ok_or("Choose the build machine.")?;
                if dockerize::detect_remote(host, &directory, cancel)? != (directory.clone(), facts)
                {
                    return Err(
                        "Project metadata changed. Detect the project and review it again.".into(),
                    );
                }
                ReviewedContext::SshFolder(recipe)
            };
            if cancel.load(Ordering::Acquire) {
                return Err("Build review canceled.".into());
            }
            Ok(BuildPlan { engine, context })
        })?);
        Ok(())
    }

    pub(super) fn show_result(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost], docker: &mut DockerPage) {
        let Some(build) = &self.last_build else {
            return;
        };
        let snapshot = build.job.snapshot();
        ui.heading("Build result");
        ui.label(format!(
            "{} · {} · {}",
            build.image,
            snapshot.target.label(),
            builds::state(snapshot.state)
        ));
        if matches!(snapshot.state, JobState::Queued | JobState::Running) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
            if let Some(progress) = build.job.build_progress() {
                ui.label(progress);
            }
            if ui.button("Cancel Build").clicked() {
                build.job.cancel();
            }
        } else if !snapshot.output.is_empty() {
            show_code(ui, &snapshot.output);
        }
        let Some(id) = build.job.built_image() else {
            return;
        };
        ui.monospace(&id);
        let binding = hosts
            .iter()
            .find(|host| host.id == build.machine)
            .map(crate::docker::ssh_engine::profile_binding);
        let available = build.machine == "local" || binding.is_some() && binding == build.binding;
        ui.horizontal_wrapped(|ui| {
            for (label, action) in [
                ("View Image", ImageHandoff::View),
                ("Create Container", build.create),
                ("Tag", ImageHandoff::Tag),
                ("Push", ImageHandoff::Push),
            ] {
                if ui
                    .add_enabled(available, egui::Button::new(label))
                    .on_disabled_hover_text(
                        "The original SSH profile is unavailable or has changed.",
                    )
                    .clicked()
                {
                    docker.queue_image_handoff(BuiltImageHandoff {
                        machine: build.machine.clone(),
                        binding: build.binding.clone(),
                        target: snapshot.target.clone(),
                        id: id.clone(),
                        tag: build.image.clone(),
                        action,
                    });
                    self.handoff_machine = Some(build.machine.clone());
                }
            }
        });
    }
}
