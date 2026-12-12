//! Validate the build target and assemble a recipe from reviewed options.

use super::*;

impl ProjectReview {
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
        if let Some(reason) = facts.manual_reason {
            return Err(reason.into());
        }
        if crate::docker::registry::Destination::parse(&self.image).is_none() {
            return Err("Enter an image tag such as my-app:dev.".into());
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
        templates::generate(
            facts,
            mode,
            &self.node,
            self.allow_unlocked,
            self.compose.then_some(Compose {
                image: &self.image,
                published_port: self.published_port,
                expose_on_network: self.exposed,
            }),
        )
    }
}

pub(super) fn dev_command_json(port: u16) -> String {
    serde_json::to_string(&templates::development_startup(port)).unwrap()
}
