//! Prepare the build on its selected engine and hand off verified images.

use super::*;
use crate::docker::jobs::JobState;

fn expand_log(state: JobState) -> bool {
    matches!(state, JobState::Failed | JobState::Unknown)
}

#[test]
fn build_errors_reveal_the_redacted_log() {
    assert!(expand_log(JobState::Failed) && expand_log(JobState::Unknown));
    assert!(!expand_log(JobState::Running) && !expand_log(JobState::Succeeded));
}

impl ProjectReview {
    // A retry must review a new snapshot, even when the previous submission failed.
    pub(super) fn take_build_plan(&mut self) -> Option<BuildPlan> {
        self.preview = None;
        self.plan.take()
    }

    pub(super) fn prepare_build(
        &mut self,
        ctx: &Context,
        hosts: &[SshRemoteHost],
        recipe: Recipe,
        docker: &mut DockerPage,
    ) -> Result<(), String> {
        self.target_allowed(hosts)?;
        let directory = self.directory.clone();
        let packaged = self.profile.is_some_and(|p| p.setup == Setup::Service);
        let npm = self.profile.is_none_or(|p| p.setup == Setup::Npm);
        let local_source = self.source == "local";
        let host = hosts.iter().find(|host| host.id == self.target).cloned();
        let facts = self.facts.clone().ok_or("Detect the project again.")?;
        let password = docker.sudo_password(host.as_ref());
        let query = docker.ssh_query(host.as_ref());
        let system_authorized = host.is_none() && docker.local_polkit;
        self.preparing = Some(start_review(ctx, move |cancel| {
            let engine = page::discover_build_engine(host.clone(), password, system_authorized, query, cancel)?;
            builds::BuildxFeatures::probe(&engine, cancel)?;
            if cancel.load(Ordering::Acquire) {
                return Err("Build review canceled.".into());
            }
            // A database directory may be live, huge or unreadable. Never walk it, even over SSH.
            let service_root = packaged.then(tempfile::tempdir).transpose().map_err(|e| e.to_string())?;
            let context = if let Some(root) = &service_root {
                ReviewedContext::Snapshot(Arc::new(Manifest::review_recipe(root.path(), &recipe, cancel)?))
            } else if local_source {
                let root = Path::new(&directory);
                let context = Manifest::review_recipe(root, &recipe, cancel)?;
                if dockerize::detect_local(root)? != facts {
                    return Err(
                        "Project metadata changed. Detect the project and review it again.".into(),
                    );
                }
                if npm {
                    check_npm_snapshot(&facts.lock, &context.files)?;
                }
                ReviewedContext::Snapshot(Arc::new(context))
            } else {
                let host = host.as_ref().ok_or("Choose the build machine.")?;
                facts.verify_remote(&directory, dockerize::detect_remote(host, &directory, cancel)?)?;
                ReviewedContext::SshFolder(Arc::new(builds::RemoteRecipe { recipe, facts }))
            };
            if cancel.load(Ordering::Acquire) {
                return Err("Build review canceled.".into());
            }
            Ok(BuildPlan { engine, context, service_root })
        })?);
        Ok(())
    }

    pub(super) fn show_result(&mut self, ui: &mut Ui, hosts: &[SshRemoteHost], docker: &mut DockerPage) {
        let Some(build) = &self.last_build else {
            return;
        };
        let snapshot = build.job.shared_snapshot();
        ui.heading("Build result");
        ui.label(format!(
            "{} · {} · {}",
            build.image,
            snapshot.target.label(),
            builds::state(snapshot.state)
        ));
        if snapshot.state.active() {
            if let Some(progress) = build.job.build_progress() {
                ui.label(progress);
            }
            if ui.button("Cancel Build").clicked() {
                build.job.cancel();
            }
        } else if !snapshot.output.is_empty() {
            show_code(ui, &snapshot.output);
        }
        if let Some(log) = build.job.build_output().filter(|log| !log.trim().is_empty() && log.trim() != snapshot.output.trim()) {
            egui::CollapsingHeader::new("Build log")
                .id_salt(("dockerize-log", snapshot.id, expand_log(snapshot.state)))
                .default_open(expand_log(snapshot.state))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(200.0).stick_to_bottom(true)
                        .show(ui, |ui| page::code(ui, &log));
                });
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
                if page::action_clicked(
                    ui, available, egui::Button::new(label),
                    "The original SSH profile is unavailable or has changed.",
                ) {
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

fn check_npm_snapshot(lock: &LockStatus, files: &[String]) -> Result<(), String> {
    let locked = match lock {
        LockStatus::Locked { file, .. } => Some(*file),
        _ => None,
    };
    for name in std::iter::once("package.json").chain(locked) {
        if !files.iter().any(|path| path == name) {
            return Err(format!("The build context excludes {name}. Check Dockerfile.dockerignore and .dockerignore before retrying."));
        }
    }
    Ok(())
}

#[test]
fn npm_snapshot_requires_the_reviewed_root_files() {
    let lock = LockStatus::Locked { manager: dockerize::PackageManager::Npm, file: "npm-shrinkwrap.json" };
    let mut files = vec!["sub/package.json".into(), "package-lock.json".into()];
    assert!(check_npm_snapshot(&lock, &files).unwrap_err().contains("package.json"));
    files.push("package.json".into());
    assert!(check_npm_snapshot(&LockStatus::Unlocked, &files).is_ok());
    assert!(check_npm_snapshot(&lock, &files).unwrap_err().contains("npm-shrinkwrap.json"));
    files.push("npm-shrinkwrap.json".into());
    assert!(check_npm_snapshot(&lock, &files).is_ok());
}
