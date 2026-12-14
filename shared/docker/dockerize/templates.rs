//! Generate production and development Docker recipes from reviewed project settings.

use crate::docker::{
    dockerize::{Facts, LockStatus, PackageManager},
    registry::Destination,
};

pub(super) const EXCLUDE_ALL: &str = "**\n";
pub(in crate::docker) const DEFAULT_NODE: &str = "24";
pub(in crate::docker) const INSTALL_WARNING: &str =
    "npm install can resolve different dependencies on future builds. Commit a lockfile for reproducible installs.";

const IGNORE: &str = include_str!("templates/application.dockerignore");
const SPA: &str = r#"RUN printf '%s\n' 'server { listen 80; root /usr/share/nginx/html; location / { try_files $uri $uri/ /index.html; } }' > /etc/nginx/conf.d/default.conf
"#;

pub(in crate::docker) enum Mode<'a> {
    Production { output: &'a str, spa: bool },
    Development { startup: &'a [String], port: u16 },
}

pub(in crate::docker) struct Compose<'a> {
    pub(in crate::docker) image: &'a str,
    pub(in crate::docker) published_port: u16,
    pub(in crate::docker) expose_on_network: bool,
}

#[derive(Clone, Debug)]
pub(in crate::docker) struct Recipe {
    pub(in crate::docker) dockerfile: String,
    pub(in crate::docker) ignore: String,
    pub(in crate::docker) compose: Option<String>,
    pub(in crate::docker) warning: Option<&'static str>,
}

pub(in crate::docker) fn development_startup(port: u16) -> Vec<String> {
    ["npm", "run", "dev", "--", "--host", "0.0.0.0", "--port"]
        .into_iter()
        .map(str::to_owned)
        .chain([port.to_string(), "--strictPort".into()])
        .collect()
}

pub(in crate::docker) fn generate(
    facts: &Facts,
    mode: Mode<'_>,
    node: &str,
    allow_unlocked: bool,
    compose: Option<Compose<'_>>,
) -> Result<Recipe, String> {
    if let Some(reason) = facts.manual_reason {
        return Err(reason.into());
    }
    let (setup, warning) = node_setup(facts, node, allow_unlocked)?;
    let (dockerfile, container_port) = match mode {
        Mode::Production { output, spa } => {
            if !facts.manifests.scripts.contains("build") {
                return Err("Production requires an npm build script.".into());
            }
            if output.split('/').any(|part| {
                matches!(part, "" | "." | "..")
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._- ".contains(&byte))
                    || part.trim().is_empty()
            }) {
                return Err("Review a relative build output folder inside the project.".into());
            }
            let copy = serde_json::to_string(&[
                format!("/app/{output}/"),
                "/usr/share/nginx/html/".into(),
            ])
            .map_err(|error| error.to_string())?;
            // Check before COPY because the Nginx base already supplies its own index.html.
            let check = if spa {
                format!("RUN test -s '/app/{output}/index.html' || {{ echo 'SPA output needs a nonempty index.html. Check the build output folder.' >&2; exit 1; }}\n")
            } else {
                String::new()
            };
            let fallback = if spa { SPA } else { "" };
            (
                format!(
                    "FROM node:{node}-bookworm-slim AS build\n{setup}RUN npm run build\n{check}\nFROM nginx:alpine\nCOPY --from=build {copy}\n{fallback}EXPOSE 80\n"
                ),
                80,
            )
        }
        Mode::Development { startup, port } => {
            if !facts.manifests.scripts.contains("dev") {
                return Err("Development requires an npm dev script.".into());
            }
            let expected = development_startup(port);
            if port == 0
                || !startup.starts_with(&expected[..4])
                || !startup.ends_with(&expected[4..])
                || startup.len() < expected.len()
                || startup[4..startup.len() - 5]
                    .iter()
                    .any(|arg| arg.is_empty() || arg == "--" || arg.contains(char::is_control))
            {
                return Err(
                    "Review an npm dev command that binds Vite to 0.0.0.0 on the selected port."
                        .into(),
                );
            }
            let startup = startup_json(startup)?;
            (
                format!("FROM node:{node}-bookworm-slim\n{setup}EXPOSE {port}\nCMD {startup}\n"),
                port,
            )
        }
    };
    finish(dockerfile, container_port, compose, warning)
}

// CMD is visible in image history and can also enter the SSH command line.
pub(super) fn startup_json(args: &[String]) -> Result<String, String> {
    static CREDENTIAL: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let credential = CREDENTIAL.get_or_init(|| {
        regex::Regex::new(
            r"(?i)(?:^|[\s_-])(?:password|passwd|requirepass|passphrase|token|secret|api[-_]?key)(?:=|\s|$)|://[^/\s@]+:[^/\s@]+@",
        ).unwrap()
    });
    if args.iter().any(|arg| {
        let option = arg.starts_with('-') || arg.contains('=') || arg.contains(char::is_whitespace);
        (option || arg.contains("://")) && credential.is_match(arg)
    }) {
        return Err("Remove credentials from the startup command. Supply them securely at runtime.".into());
    }
    serde_json::to_string(args).map_err(|error| error.to_string())
}

pub(super) fn node_setup(facts: &Facts, node: &str, allow_unlocked: bool) -> Result<(String, Option<&'static str>), String> {
    let version =
        Version::parse(node).ok_or("Enter a numeric Node image version, such as 24 or 22.14.0.")?;
    if facts
        .node
        .as_deref()
        .is_some_and(|range| !supports_node(range, version))
    {
        return Err(format!(
            "Node {node} could not be verified against engines.node ({}). Choose a compatible version or use a manual Dockerfile.",
            facts.node.as_deref().unwrap_or_default()
        ));
    }

    let (lock, install, warning) = match facts.lock {
        LockStatus::Locked {
            manager: PackageManager::Npm,
            file,
        } => (Some(file), "ci", None),
        LockStatus::Unlocked if allow_unlocked => (None, "install", Some(INSTALL_WARNING)),
        LockStatus::Unlocked => return Err(INSTALL_WARNING.into()),
        _ => return Err("An unambiguous npm lockfile is required.".into()),
    };
    // npm runs project lifecycle scripts during installation, before a later COPY could supply them.
    if facts.manifests.install_needs_source {
        return Ok((format!("WORKDIR /app\nCOPY . .\nRUN npm {install}\n"), warning));
    }
    let package_files: Vec<&str> = std::iter::once("package.json")
        .chain(lock)
        .chain(["./"])
        .collect();
    let package_files = serde_json::to_string(&package_files).map_err(|error| error.to_string())?;
    let setup = format!("WORKDIR /app\nCOPY {package_files}\nRUN npm {install}\nCOPY . .\n");

    Ok((setup, warning))
}

pub(super) fn finish(
    dockerfile: String, container_port: u16, compose: Option<Compose<'_>>, warning: Option<&'static str>,
) -> Result<Recipe, String> {
    let compose = compose
        .map(|options| {
            if options.published_port == 0 || Destination::parse(options.image).is_none() {
                return Err("Compose requires a valid image tag and published port.".to_owned());
            }
            let address = if options.expose_on_network {
                "0.0.0.0"
            } else {
                "127.0.0.1"
            };
            Ok(format!(
                "services:\n  app:\n    image: \"{}\"\n    ports:\n      - \"{address}:{}:{container_port}\"\n",
                options.image, options.published_port
            ))
        })
        .transpose()?;
    Ok(Recipe {
        dockerfile,
        ignore: IGNORE.to_owned(),
        compose,
        warning,
    })
}

type Number = [u32; 3];

#[derive(Clone, Copy)]
struct Version {
    number: Number,
    parts: usize,
}

impl Version {
    fn parse(value: &str) -> Option<Self> {
        let mut number = [0; 3];
        let mut parts = 0;
        for part in value.split('.') {
            if !part.bytes().all(|byte| byte.is_ascii_digit())
                || (part.len() > 1 && part.starts_with('0'))
            {
                return None;
            }
            *number.get_mut(parts)? = u32::from(part.parse::<u16>().ok()?);
            parts += 1;
        }
        Some(Self { number, parts })
    }

    fn next(self, part: usize) -> Number {
        let mut number = self.number;
        number[part] += 1;
        number[part + 1..].fill(0);
        number
    }
}

fn supports_node(range: &str, selected: Version) -> bool {
    let first = selected.number;
    let mut last = first;
    last[selected.parts..].fill(u32::MAX);
    // shortcut: reject unsupported npm range syntax until it can be evaluated without executing project tools.
    range.split("||").any(|alternatives| {
        !alternatives.trim().is_empty()
            && alternatives.split_whitespace().all(|term| {
                if term == "*" {
                    return true;
                }
                let operator = [">=", "<=", ">", "<", "^", "~", "="]
                    .into_iter()
                    .find(|prefix| term.starts_with(prefix))
                    .unwrap_or("");
                let digits = &term[operator.len()..];
                let digits = digits.strip_prefix('v').unwrap_or(digits);
                let digits = [".x.x", ".*.*", ".x", ".*", ".X.X", ".X"]
                    .into_iter()
                    .find_map(|suffix| digits.strip_suffix(suffix))
                    .unwrap_or(digits);
                let Some(version) = Version::parse(digits) else {
                    return false;
                };
                let minimum = version.number;
                let following = version.next(version.parts - 1);
                match operator {
                    ">=" => first >= minimum,
                    ">" if version.parts < 3 => first >= following,
                    ">" => first > minimum,
                    "<" => last < minimum,
                    "<=" if version.parts < 3 => last < following,
                    "<=" => last <= minimum,
                    "~" => first >= minimum && last < version.next((version.parts - 1).min(1)),
                    "^" => {
                        let part = minimum[..version.parts]
                            .iter()
                            .position(|component| *component != 0)
                            .unwrap_or(version.parts - 1);
                        first >= minimum && last < version.next(part)
                    }
                    _ => first >= minimum && last < following,
                }
            })
    })
}

#[cfg(test)]
mod tests;
