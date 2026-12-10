//! Generate production and development Docker recipes from reviewed project settings.

use crate::docker::{
    dockerize::{Facts, LockStatus, PackageManager},
    registry::Destination,
};

pub(in crate::docker) const DEFAULT_NODE: &str = "24";
pub(in crate::docker) const INSTALL_WARNING: &str =
    "npm install can resolve different dependencies on future builds. Commit a lockfile for reproducible installs.";

const IGNORE: &str = ".git\n**/.git\n**/node_modules\n**/.env*\n**/.npmrc\n**/.netrc\n**/.ssh\n**/*.pem\n**/*.key\n**/*.p12\n**/*.pfx\ndist\ncoverage\n";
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
    let package_files: Vec<&str> = std::iter::once("package.json")
        .chain(lock)
        .chain(["./"])
        .collect();
    let package_files = serde_json::to_string(&package_files).map_err(|error| error.to_string())?;
    let setup = format!("WORKDIR /app\nCOPY {package_files}\nRUN npm {install}\nCOPY . .\n");

    let (dockerfile, container_port) = match mode {
        Mode::Production { output, spa } => {
            if facts.build_script.is_none() {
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
            let fallback = if spa { SPA } else { "" };
            (
                format!(
                    "FROM node:{node}-bookworm-slim AS build\n{setup}RUN npm run build\n\nFROM nginx:alpine\nCOPY --from=build {copy}\n{fallback}EXPOSE 80\n"
                ),
                80,
            )
        }
        Mode::Development { startup, port } => {
            if facts.dev_script.is_none() {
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
            let startup = serde_json::to_string(startup).map_err(|error| error.to_string())?;
            (
                format!("FROM node:{node}-bookworm-slim\n{setup}EXPOSE {port}\nCMD {startup}\n"),
                port,
            )
        }
    };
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
mod tests {
    use super::*;
    use crate::docker::dockerize::detect;

    fn project(locked: bool) -> Facts {
        detect(
            |name| Ok(locked && name == "package-lock.json"),
            |name, _| match name {
                "package.json" => Ok(Some(r#"{"devDependencies":{"vite":"^7"},"scripts":{"build":"vite build","dev":"vite"},"engines":{"node":"^20.19.0 || >=22.12.0"}}"#.into())),
                "package-lock.json" if locked => Ok(Some(r#"{"lockfileVersion":3}"#.into())),
                _ => Ok(None),
            },
        )
        .unwrap()
    }

    #[test]
    fn production_copies_reviewed_output_and_serves_spa() {
        let recipe = generate(
            &project(true),
            Mode::Production {
                output: "public/site output",
                spa: true,
            },
            DEFAULT_NODE,
            false,
            Some(Compose {
                image: "demo:local",
                published_port: 8080,
                expose_on_network: false,
            }),
        )
        .unwrap();
        assert!(recipe.dockerfile.contains("RUN npm ci"));
        assert!(recipe.dockerfile.contains("RUN npm run build"));
        assert!(recipe.dockerfile.contains("\"/app/public/site output/\""));
        assert!(recipe
            .dockerfile
            .contains("try_files $uri $uri/ /index.html"));
        assert!(!recipe.dockerfile.contains("vite preview"));
        assert!(recipe.ignore.contains("**/.env*"));
        assert!(recipe.compose.unwrap().contains("127.0.0.1:8080:80"));
    }

    #[test]
    fn development_requires_compatible_node_and_unlocked_opt_in() {
        let facts = project(false);
        let startup = development_startup(5174);
        let mode = || Mode::Development {
            startup: &startup,
            port: 5174,
        };
        assert!(generate(&facts, mode(), "22", true, None).is_err());
        assert!(generate(&facts, mode(), "22.12", false, None).is_err());
        let recipe = generate(&facts, mode(), "22.12", true, None).unwrap();
        assert!(recipe.dockerfile.contains("RUN npm install"));
        assert!(recipe.dockerfile.contains(
            r#"CMD ["npm","run","dev","--","--host","0.0.0.0","--port","5174","--strictPort"]"#
        ));
        assert_eq!(recipe.warning, Some(INSTALL_WARNING));
        assert!(generate(
            &facts,
            Mode::Development {
                startup: &startup,
                port: 5173
            },
            "24",
            true,
            None
        )
        .is_err());
        assert!(generate(
            &project(true),
            Mode::Production {
                output: "../outside",
                spa: false
            },
            "24",
            false,
            None
        )
        .is_err());
    }
}
