//! Read project metadata without executing project code.

pub(super) mod files;
pub(super) mod remote_files;
pub(super) mod templates;
pub mod review;

use super::context_upload::{is_link, open_regular};
use serde_json::Value;
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

const CONFIG_LIMIT: u64 = 256 * 1024;
const LOCK_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PackageManager {
    Npm,
    Yarn,
    Pnpm,
    Bun,
}

impl PackageManager {
    fn parse(value: &str) -> Option<Self> {
        match value.split('@').next()? {
            "npm" => Some(Self::Npm),
            "yarn" => Some(Self::Yarn),
            "pnpm" => Some(Self::Pnpm),
            "bun" => Some(Self::Bun),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum LockStatus {
    Locked {
        manager: PackageManager,
        file: &'static str,
    },
    Unlocked,
    Conflicting,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Facts {
    pub(super) name: Option<String>,
    pub(super) manager: Option<PackageManager>,
    pub(super) declared_manager: Option<String>,
    pub(super) lock: LockStatus,
    pub(super) node: Option<String>,
    pub(super) build_script: Option<String>,
    pub(super) dev_script: Option<String>,
    pub(super) vite: bool,
    pub(super) framework: Option<&'static str>,
    pub(super) output: Option<String>,
    pub(super) manual_reason: Option<&'static str>,
    pub(super) existing_dockerfile: bool,
    pub(super) existing_ignore: bool,
    pub(super) existing_recipe_ignore: bool,
    pub(super) existing_compose: bool,
}

const LOCKS: &[(&str, PackageManager)] = &[
    ("package-lock.json", PackageManager::Npm),
    ("npm-shrinkwrap.json", PackageManager::Npm),
    ("yarn.lock", PackageManager::Yarn),
    ("pnpm-lock.yaml", PackageManager::Pnpm),
    ("bun.lock", PackageManager::Bun),
    ("bun.lockb", PackageManager::Bun),
];

const VITE_CONFIG: &[&str] = &[
    "vite.config.js",
    "vite.config.mjs",
    "vite.config.cjs",
    "vite.config.ts",
    "vite.config.mts",
    "vite.config.cts",
];

pub(super) fn detect_local(root: &Path) -> Result<Facts, String> {
    let metadata = fs::symlink_metadata(root).map_err(problem)?;
    if !metadata.is_dir() || is_link(&metadata) {
        return Err("Choose a regular project directory.".into());
    }
    let root = root.canonicalize().map_err(problem)?;
    detect(
        |name| project_file(&root, name).map(|item| item.is_some()),
        |name, limit| {
            let Some((path, metadata)) = project_file(&root, name)? else {
                return Ok(None);
            };
            if metadata.len() > limit {
                return Err(format!("{name} exceeds the detection size limit."));
            }
            let file = open_regular(&path, &metadata).map_err(problem)?;
            let mut contents = String::new();
            file.take(limit + 1)
                .read_to_string(&mut contents)
                .map_err(problem)?;
            if contents.len() as u64 > limit {
                return Err(format!("{name} grew beyond the detection size limit."));
            }
            Ok(Some(contents))
        },
    )
}

pub(super) fn detect_remote(
    host: &crate::config::SshRemoteHost,
    directory: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(String, Facts), String> {
    use crate::docker::ssh_engine::build_docker_binary_ssh_command;
    use crate::remote::{shell_quote, ssh_probe_output_with_limit};
    use base64::Engine as _;

    let trimmed = directory.trim_end_matches('/');
    let directory = if trimmed.is_empty() && directory.starts_with('/') {
        "/"
    } else {
        trimmed
    };
    if directory.chars().any(char::is_control) {
        return Err("Enter a valid project folder on the source machine.".into());
    }
    let project = match directory {
        "" => "'.'".into(),
        "~" => "\"$HOME\"".into(),
        path if path.starts_with("~/") => format!("\"$HOME\"/{}", shell_quote(&path[2..])),
        path if path.starts_with('/') => shell_quote(path),
        path => shell_quote(&format!("./{path}")),
    };
    let mut script = String::new();
    if !host.remote_cwd.trim().is_empty() {
        script.push_str(&format!(
            "cd -- {} 2>/dev/null || true\n",
            shell_quote(host.remote_cwd.trim())
        ));
    }
    script.push_str(&format!(
        "set -eu\nproject={project}\n[ ! -L \"$project\" ] && cd -P \"$project\" || exit 1\npwd -P\n",
    ));
    script.push_str(
        r#"record() {
    if [ -L "$1" ] || { [ -e "$1" ] && [ ! -f "$1" ]; }; then exit 1; fi
    if [ ! -f "$1" ]; then return; fi
    printf '%s ' "$1"
    if [ "$2" -gt 0 ]; then
        [ "$(stat -c '%s' -- "$1")" -le "$2" ] || exit 1
        head -c "$(($2 + 1))" -- "$1" | base64 -w 0
    fi
    printf '\n'
}
"#,
    );
    // Leave room for the working directory, then budget for each encoded record.
    let mut max_output = 16 * 1024;
    for (file, limit) in std::iter::once(("package.json", CONFIG_LIMIT))
        .chain(VITE_CONFIG.iter().copied().map(|file| (file, CONFIG_LIMIT)))
        .chain(LOCKS.iter().map(|&(file, manager)| {
            (
                file,
                if manager == PackageManager::Npm {
                    LOCK_LIMIT
                } else {
                    0
                },
            )
        }))
        .chain(
            [
                "Dockerfile",
                ".dockerignore",
                "Dockerfile.dockerignore",
                "compose.yaml",
                "compose.yml",
                "docker-compose.yaml",
                "docker-compose.yml",
            ]
            .into_iter()
            .map(|file| (file, 0)),
        )
    {
        use std::fmt::Write as _;
        writeln!(script, "record {} {limit}", shell_quote(file)).unwrap();
        max_output += file.len() as u64 + 2 + (limit + 1).div_ceil(3) * 4;
    }
    let output = ssh_probe_output_with_limit(
        Some(host),
        build_docker_binary_ssh_command(host, &script),
        std::time::Duration::from_secs(15),
        Some(cancel),
        max_output,
    )
    .map_err(|error| format!("Could not inspect the SSH project: {error}"))?;
    if !output.status.success() {
        return Err("Could not read project metadata on the selected SSH host. Check the folder, permissions and SSH connection.".into());
    }
    let text = std::str::from_utf8(&output.stdout).map_err(|_| "Invalid SSH metadata response.")?;
    let (directory, text) = text
        .split_once('\n')
        .filter(|(path, _)| path.starts_with('/') && !path.chars().any(char::is_control))
        .ok_or("The SSH host did not return an absolute project folder.")?;
    let entries: std::collections::HashMap<_, _> = text
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect();
    let facts = detect(
        |name| Ok(entries.contains_key(name)),
        |name, limit| {
            entries
                .get(name)
                .map(|data| {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|_| "Invalid SSH metadata response.".to_owned())?;
                    if bytes.len() as u64 > limit {
                        return Err(format!("{name} exceeds the detection size limit."));
                    }
                    String::from_utf8(bytes).map_err(|_| format!("{name} must be UTF-8."))
                })
                .transpose()
        },
    )?;
    Ok((directory.into(), facts))
}

fn project_file(
    root: &Path,
    name: &str,
) -> Result<Option<(std::path::PathBuf, fs::Metadata)>, String> {
    let path = root.join(name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && !is_link(&metadata) => {
            if !path.canonicalize().map_err(problem)?.starts_with(root) {
                return Err(format!("{name} resolves outside the project."));
            }
            Ok(Some((path, metadata)))
        }
        Ok(_) => Err(format!("{name} must be a regular file inside the project.")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(problem(error)),
    }
}

fn problem(error: io::Error) -> String {
    format!("Could not read project metadata: {error}")
}

pub(super) fn detect(
    mut exists: impl FnMut(&str) -> Result<bool, String>,
    mut read: impl FnMut(&str, u64) -> Result<Option<String>, String>,
) -> Result<Facts, String> {
    let package = read("package.json", CONFIG_LIMIT)?
        .map(|contents| {
            serde_json::from_str::<Value>(&contents)
                .map_err(|_| "package.json is not valid JSON.".to_owned())
        })
        .transpose()?;
    if package
        .as_ref()
        .is_some_and(|metadata| !metadata.is_object())
    {
        return Err("package.json must contain a JSON object.".into());
    }
    let metadata = package.as_ref().unwrap_or(&Value::Null);
    let string = |value: &Value| {
        value
            .as_str()
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
    };
    let build_script = string(&metadata["scripts"]["build"]);
    let dev_script = string(&metadata["scripts"]["dev"]);
    let declared_manager = string(&metadata["packageManager"]);
    let declared = declared_manager.as_deref().and_then(PackageManager::parse);
    let mut found = Vec::new();
    for &(file, manager) in LOCKS {
        if exists(file)? {
            found.push((file, manager));
        }
    }
    let mut bad_npm_lock = false;
    let lock = match found.as_slice() {
        [] => LockStatus::Unlocked,
        &[(file, manager)] if declared.is_none_or(|expected| expected == manager) => {
            if manager == PackageManager::Npm {
                bad_npm_lock = read(file, LOCK_LIMIT)?
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .and_then(|lock| lock["lockfileVersion"].as_u64())
                    .is_none_or(|version| !(1..=3).contains(&version));
            }
            LockStatus::Locked { manager, file }
        }
        _ => LockStatus::Conflicting,
    };
    let manager = declared.or_else(|| match lock {
        LockStatus::Locked { manager, .. } => Some(manager),
        LockStatus::Unlocked if declared_manager.is_none() && package.is_some() => {
            Some(PackageManager::Npm)
        }
        _ => None,
    });
    let dependency = |name: &str| {
        ["dependencies", "devDependencies", "optionalDependencies"]
            .iter()
            .any(|group| metadata[group].get(name).is_some())
    };
    let vite = dependency("vite");
    let framework = vite.then(|| {
        [
            ("react", "React + Vite"),
            ("vue", "Vue + Vite"),
            ("svelte", "Svelte + Vite"),
            ("solid-js", "Solid + Vite"),
        ]
        .into_iter()
        .find_map(|(package, label)| dependency(package).then_some(label))
        .unwrap_or("Vite")
    });
    let mut vite_configs = Vec::new();
    if vite {
        for file in VITE_CONFIG {
            if let Some(config) = read(file, CONFIG_LIMIT)? {
                vite_configs.push(config);
            }
        }
    }
    let ssr = [
        "next",
        "nuxt",
        "astro",
        "@sveltejs/kit",
        "@remix-run/dev",
        "@vitejs/plugin-rsc",
        "vite-plugin-ssr",
        "vike",
    ]
    .iter()
    .any(|name| dependency(name))
        || build_script.as_deref().is_some_and(|script| {
            script
                .split_whitespace()
                .any(|word| word == "--ssr" || word.starts_with("--ssr="))
        })
        || vite_configs.iter().any(|config| {
            let compact: String = config.chars().filter(|ch| !ch.is_whitespace()).collect();
            compact.contains("ssr:true") || compact.contains("ssrBuild:true")
        });
    let manual_reason = if package.is_none() {
        Some("No package.json. Use an existing or manual Dockerfile.")
    } else if lock == LockStatus::Conflicting {
        Some("Package manager declarations and lockfiles conflict.")
    } else if bad_npm_lock {
        Some("The npm lockfile is missing valid lockfile metadata.")
    } else if manager != Some(PackageManager::Npm) {
        Some("This package manager needs an existing or manual Dockerfile.")
    } else if metadata.get("workspaces").is_some() {
        Some("Workspaces need an existing or manual Dockerfile.")
    } else if ssr {
        Some("Server-rendered projects need an existing or manual Dockerfile.")
    } else if !vite || (build_script.is_none() && dev_script.is_none()) {
        Some("Automatic templates require a Vite project with a build or development script.")
    } else {
        None
    };
    let output = if !vite {
        None
    } else if vite_configs.is_empty() {
        Some("dist".into())
    } else if vite_configs.len() == 1 {
        literal_output(&vite_configs[0])
    } else {
        None
    };
    Ok(Facts {
        name: string(&metadata["name"]),
        manager,
        declared_manager,
        lock,
        node: string(&metadata["engines"]["node"]),
        build_script,
        dev_script,
        vite,
        framework,
        output,
        manual_reason,
        existing_dockerfile: exists("Dockerfile")?,
        existing_ignore: exists(".dockerignore")?,
        existing_recipe_ignore: exists("Dockerfile.dockerignore")?,
        existing_compose: exists("compose.yaml")?
            || exists("compose.yml")?
            || exists("docker-compose.yaml")?
            || exists("docker-compose.yml")?,
    })
}

fn literal_output(config: &str) -> Option<String> {
    static LITERAL: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let regex = LITERAL.get_or_init(|| {
        regex::Regex::new(
            r#"(?m)\boutDir\s*:\s*(?:"([A-Za-z0-9_./-]+)"|'([A-Za-z0-9_./-]+)')\s*[,}]"#,
        )
        .unwrap()
    });
    if config.matches("outDir").count() != 1 {
        return None;
    }
    let captures = regex.captures(config)?;
    let value = captures.get(1).or_else(|| captures.get(2))?.as_str();
    (!value.starts_with('/')
        && value
            .split('/')
            .all(|part| !matches!(part, "" | "." | "..")))
    .then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VITE: &str = r#"{"name":"example","devDependencies":{"vite":"^7.0.0"},"scripts":{"build":"vite build","dev":"vite"},"engines":{"node":">=22"}}"#;

    fn fixture(files: &[(&str, &str)]) -> Facts {
        detect(
            |name| Ok(files.iter().any(|(file, _)| *file == name)),
            |name, _| {
                Ok(files
                    .iter()
                    .find(|(file, _)| *file == name)
                    .map(|(_, text)| text.to_string()))
            },
        )
        .unwrap()
    }

    #[test]
    fn detects_locked_and_unlocked_vite_projects() {
        let locked = fixture(&[
            ("package.json", VITE),
            ("package-lock.json", r#"{"lockfileVersion":3}"#),
        ]);
        assert_eq!(
            locked.lock,
            LockStatus::Locked {
                manager: PackageManager::Npm,
                file: "package-lock.json"
            }
        );
        assert_eq!(locked.output.as_deref(), Some("dist"));
        assert_eq!(locked.node.as_deref(), Some(">=22"));
        assert!(locked.manual_reason.is_none());
        assert_eq!(
            fixture(&[("package.json", VITE)]).lock,
            LockStatus::Unlocked
        );
    }

    #[test]
    fn dynamic_vite_paths_require_review() {
        assert_eq!(
            literal_output("export default { build: { outDir: 'public/site' } }").as_deref(),
            Some("public/site")
        );
        assert!(
            literal_output("export default { build: { outDir: process.env.OUTPUT } }").is_none()
        );
        assert!(literal_output("export default { build: { outDir: '../outside' } }").is_none());
    }

    #[test]
    fn conflicting_and_unsupported_projects_require_a_manual_recipe() {
        let conflicting = fixture(&[
            ("package.json", VITE),
            ("package-lock.json", "{}"),
            ("pnpm-lock.yaml", ""),
        ]);
        assert_eq!(conflicting.lock, LockStatus::Conflicting);
        assert!(conflicting.manual_reason.is_some());
        assert!(
            fixture(&[("package.json", r#"{"workspaces":["packages/*"]}"#)])
                .manual_reason
                .is_some()
        );
        assert!(fixture(&[
            ("package.json", VITE),
            ("vite.config.ts", "export default { build: { ssr: true } }")
        ])
        .manual_reason
        .is_some());
        assert!(fixture(&[("package.json", VITE), ("yarn.lock", "")])
            .manual_reason
            .is_some());
    }
}
