//! Validate the build target and assemble a recipe from reviewed options.

use super::*;

impl ProjectReview {
    pub(super) fn apply_detection(&mut self, facts: Facts) {
        self.profile = services::resolve(&facts, self.launch);
        self.custom_base = self.profile.map_or("", |p| p.base).into();
        self.production = self.profile.is_none() && facts.manifests.scripts.contains("build")
            && !(self.launch.preset == Some("npm run dev") && facts.manifests.scripts.contains("dev"));
        self.output = facts.output.clone().unwrap_or_default();
        self.container_port = match self.profile {
            Some(profile) if profile.setup == Setup::Service || self.launch.port == 0 => profile.port,
            _ if self.launch.port != 0 => self.launch.port,
            _ => 5173,
        };
        self.startup = self.default_startup_for(self.container_port);
        let fallback = self.profile.map_or("app", |profile| profile.name);
        let name = facts.name.as_deref().or(facts.manifests.project.as_deref()).unwrap_or(fallback);
        let name = name.trim_start_matches('@').to_ascii_lowercase().replace(' ', "-");
        self.image = format!("{name}:dev");
        if crate::docker::registry::Destination::parse(&self.image).is_none() {
            self.image = "app:dev".into();
        }
        self.facts = Some(facts);
    }

    pub(super) fn default_startup_for(&self, port: u16) -> String {
        self.profile.map_or_else(|| dev_command_json(port), |p| p.startup(port))
    }

    pub(super) fn needs_upload(&self) -> bool {
        self.source == "local" && self.target != "local"
    }

    pub(super) fn target_allowed(&self, hosts: &[SshRemoteHost]) -> Result<(), &'static str> {
        if self.target != "local" && !hosts.iter().any(|host| host.id == self.target) {
            return Err("Choose an available build machine.");
        }
        if self.source != "local" && self.target != self.source {
            return Err(
                "Build SSH sources on their source machine, or choose a local project to upload.",
            );
        }
        Ok(())
    }

    pub(super) fn recipe(&self) -> Result<Recipe, String> {
        let facts = self.facts.as_ref().ok_or("Detect the project first.")?;
        if let Some(reason) = facts.manual_reason.filter(|_| self.profile.is_none()) {
            return Err(reason.into());
        }
        if crate::docker::registry::Destination::parse(&self.image).is_none() {
            return Err("Enter an image tag such as my-app:dev.".into());
        }
        let compose = self.compose.then_some(Compose {
            image: &self.image,
            published_port: self.published_port,
            expose_on_network: self.exposed,
        });
        if let Some(profile) = self.profile {
            let runtime = if profile.setup == Setup::Npm { &self.node } else { &self.custom_base };
            return profile.generate(facts, self.container_port, &self.startup, runtime, self.allow_unlocked, compose);
        }
        let startup: Vec<String>;
        let mode = if self.production {
            Mode::Production {
                output: &self.output,
                spa: self.spa,
            }
        } else {
            startup = serde_json::from_str(&self.startup)
                .map_err(|_| "Enter the startup command as a JSON string array.")?;
            Mode::Development {
                startup: &startup,
                port: self.container_port,
            }
        };
        templates::generate(facts, mode, &self.node, self.allow_unlocked, compose)
    }
}

pub(super) fn dev_command_json(port: u16) -> String {
    serde_json::to_string(&templates::development_startup(port)).unwrap()
}
