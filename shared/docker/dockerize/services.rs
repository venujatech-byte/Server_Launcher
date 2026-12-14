//! Resolve saved server commands and root manifests without evaluating project code.

mod applications;
mod infrastructure;
#[cfg(test)]
mod tests;

use super::{Facts, Launch, LockStatus, PackageManager, templates::{self, Compose, Recipe}};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Setup {
    Custom,
    Npm,
    Python,
    Source(&'static str),
    Service,
    Stack,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Profile {
    pub name: &'static str,
    pub base: &'static str,
    pub port: u16,
    pub setup: Setup,
    pub command: &'static str,
    pub note: &'static str,
}

impl Profile {
    pub fn custom() -> Self {
        Self::new("Custom runtime", "", 8080, Setup::Custom, "")
            .note("Use an image containing your dependencies. Files are copied to /app. Enter a JSON command without secrets.")
    }

    fn new(name: &'static str, base: &'static str, port: u16, setup: Setup, command: &'static str) -> Self {
        Self { name, base, port, setup, command, note: "" }
    }

    fn note(mut self, note: &'static str) -> Self {
        self.note = note;
        self
    }

    pub fn startup(self, port: u16) -> String {
        let command = self.command.replace("@port", &port.to_string());
        serde_json::to_string(&command.split_ascii_whitespace().collect::<Vec<_>>()).unwrap_or_default()
    }

    pub fn generate(
        self, facts: &Facts, port: u16, startup: &str, runtime: &str, unlocked: bool, compose: Option<Compose<'_>>,
    ) -> Result<Recipe, String> {
        if port == 0 || (self.setup == Setup::Service && port != self.port) {
            return Err("Use the service’s internal port and change the published port instead.".into());
        }
        let mut warning = None;
        let mut dockerfile = match self.setup {
            Setup::Custom | Setup::Python | Setup::Source(_) => {
                if crate::docker::registry::Destination::parse(runtime).is_none() || runtime == "scratch" {
                    return Err("Enter a runtime image such as python:3.12-slim.".into());
                }
                let mut file = format!("FROM {runtime}\nWORKDIR /app\nCOPY . .\n");
                match self.setup {
                    Setup::Python => file.push_str(&applications::python_setup(facts, self)?),
                    Setup::Source(steps) => file.push_str(steps),
                    _ => {}
                }
                file
            }
            Setup::Npm => {
                let node = runtime;
                if facts.manager != Some(PackageManager::Npm) || facts.manifests.workspace
                    || matches!(facts.lock, LockStatus::Conflicting) || facts.manifests.bad_lock {
                    return Err("Review the npm project, workspace settings and lockfile before building.".into());
                }
                let (setup, notice) = templates::node_setup(facts, node, unlocked)?;
                warning = notice;
                format!("FROM node:{node}-bookworm-slim\n{setup}")
            }
            Setup::Service => infrastructure::setup(self),
            Setup::Stack => return Err(self.note.into()),
        };
        if self.setup != Setup::Service {
            dockerfile.push_str(&format!("ENV PORT={port} HOST=0.0.0.0\n"));
        }
        dockerfile.push_str(&format!("EXPOSE {port}\n"));
        if self.setup != Setup::Service || !self.command.is_empty() {
            let args: Vec<String> = serde_json::from_str(startup)
                .map_err(|_| "Enter the startup command as a JSON string array.")?;
            if args.is_empty() || args.iter().any(|a| a.is_empty() || a.chars().any(char::is_control))
                || (self.setup == Setup::Service && startup != self.startup(port)) {
                return Err("Check the startup arguments before building.".into());
            }
            let entry = match (self.setup, args[0].as_str(), args.get(1).map(String::as_str)) {
                (Setup::Source("") | Setup::Npm, "node", Some(file @ ("server.js" | "index.js"))) => Some(file),
                (Setup::Npm, "npm", Some("start")) if !facts.manifests.scripts.contains("start") => Some("server.js"),
                _ => None,
            };
            if let Some(file) = entry {
                if !facts.manifests.has(file) && !facts.manifests.install_needs_source {
                    return Err(format!("Missing {file}. Review the project folder or startup command."));
                }
                dockerfile.push_str(&format!(
                    "RUN test -f {file} || {{ echo 'Missing {file} in /app. Check ignore rules and startup command.' >&2; exit 1; }}\n"
                ));
            }
            if self.setup == Setup::Npm && args[0] == "npm" {
                let script = match args.get(1).map(String::as_str) {
                    Some("run" | "run-script") => Some(args.get(2).map(String::as_str)
                        .filter(|s| !s.starts_with('-')).ok_or("Choose a script from package.json first; put options after it.")?),
                    _ => None,
                };
                if let Some(name) = script.filter(|name| !facts.manifests.scripts.contains(*name)) {
                    return Err(format!("package.json has no {name} script. Review the startup command."));
                }
            }
            let cmd = templates::startup_json(&args)?;
            dockerfile.push_str(&format!("CMD {cmd}\n"));
        }
        let mut recipe = templates::finish(dockerfile, port, compose, warning)?;
        if self.setup == Setup::Service {
            // Base images must never receive project files or existing database contents.
            recipe.ignore = templates::EXCLUDE_ALL.into();
        }
        Ok(recipe)
    }
}

pub(super) fn packaged(launch: Launch) -> bool {
    launch.preset.and_then(infrastructure::profile).is_some_and(|p| p.setup == Setup::Service)
}

pub(super) fn resolve(facts: &Facts, launch: Launch) -> Option<Profile> {
    let hints = &facts.manifests;
    let command = launch.preset.unwrap_or_default();
    if let Some(service) = infrastructure::profile(command) {
        return Some(service);
    }
    if let Some(project) = applications::profile(command, facts) {
        return Some(project);
    }
    if !facts.vite && !facts.existing_compose && !facts.existing_dockerfile
        && facts.manager == Some(PackageManager::Npm) && hints.has("package.json")
        && !hints.workspace && !hints.bad_lock && facts.lock != LockStatus::Conflicting
    {
        return Some(Profile::new("npm project", "node", 3000, Setup::Npm, "")
            .note("Enter a reviewed startup command using a script from package.json. Saved server commands are not copied."));
    }
    if facts.vite || facts.manager.is_some() || !command.is_empty() {
        return None;
    }
    if hints.has("redis.conf") {
        infrastructure::profile("redis-server")
    } else if hints.has("Caddyfile") {
        applications::profile("caddy run --config ./Caddyfile", facts)
    } else if facts.existing_compose {
        infrastructure::profile("docker compose up")
    } else {
        None
    }
}
