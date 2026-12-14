//! Read bounded project manifests as data. Keep only package hints and change fingerprints.

use super::CONFIG_LIMIT;
use serde_json::Value;
use zeroize::Zeroizing;

// Read pyproject.toml before classifying requirements.txt as an install source or an export.
pub(super) const TEXT: &[&str] = &[
    "pyproject.toml", "requirements.txt", "Cargo.toml", "composer.json", "go.mod", "firebase.json",
];
pub(super) const LOCKFILES: &[&str] = &[
    "uv.lock", "poetry.lock", "Gemfile.lock", "mix.lock", "Cargo.lock", "composer.lock", "go.sum",
];
pub(super) const MARKERS: &[&str] = &[
    "main.py", "app.py", "wsgi.py", "manage.py", "server.js", "index.js", "artisan", "Gemfile",
    "mix.exs", "pom.xml", "mvnw", "global.json", "angular.json",
    "Caddyfile", "redis.conf",
    "compose.yaml", "compose.yml", "docker-compose.yaml", "docker-compose.yml",
];

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::docker) struct Manifests {
    pub files: Vec<&'static str>,
    pub dependencies: Vec<&'static str>,
    pub scripts: std::collections::BTreeSet<String>,
    pub project: Option<String>,
    pub python: Option<String>,
    pub pep621: bool,
    pub poetry_dependencies: bool,
    pub workspace: bool,
    pub install_needs_source: bool,
    pub bad_lock: bool,
    pub(super) digest: [u8; 32],
}

impl Manifests {
    pub fn compose_file(&self) -> Option<&'static str> {
        ["compose.yaml", "compose.yml", "docker-compose.yaml", "docker-compose.yml"]
            .into_iter().find(|name| self.has(name))
    }

    pub fn has(&self, file: &str) -> bool {
        self.files.contains(&file)
    }

    pub fn uses_requirements(&self) -> bool {
        self.has("requirements.txt")
            && !(self.has("poetry.lock") && (self.pep621 || self.poetry_dependencies))
    }

    pub(super) fn scan(
        package: &Value,
        mut exists: impl FnMut(&str) -> Result<bool, String>,
        mut read: impl FnMut(&str, u64) -> Result<Option<String>, String>,
    ) -> Result<Self, String> {
        let mut result = Self::default();
        if package.is_object() {
            result.files.push("package.json");
            result.install_needs_source = [
                "preinstall", "install", "postinstall", "prepublish", "preprepare", "prepare", "postprepare",
            ].iter().any(|name| package["scripts"][*name].is_string())
                || ["dependencies", "devDependencies", "optionalDependencies"].iter().any(|group| {
                    package[*group].as_object().is_some_and(|deps| deps.values().any(|value| {
                        value.as_str().is_some_and(|s| s.starts_with("file:") || s.starts_with("./"))
                    }))
                });
        }
        for &marker in MARKERS {
            if exists(marker)? {
                result.files.push(marker);
            }
        }
        for name in ["next", "nuxt", "@sveltejs/kit", "astro", "@angular/core", "express",
            "@nestjs/core", "@strapi/strapi", "expo", "react-native", "storybook", "vite"] {
            if ["dependencies", "devDependencies", "optionalDependencies"].iter()
                .any(|group| package[group].get(name).is_some()) {
                result.dependencies.push(name);
            }
        }
        if let Some(scripts) = package["scripts"].as_object() {
            for (name, command) in scripts {
                if command.as_str().is_some_and(|s| !s.trim().is_empty()) {
                    result.scripts.insert(name.clone());
                }
            }
        }
        for &file in LOCKFILES {
            if read(file, super::LOCK_LIMIT)?.map(Zeroizing::new).is_some() {
                result.files.push(file);
            }
        }
        for &file in TEXT {
            let Some(text) = read(file, CONFIG_LIMIT)?.map(Zeroizing::new) else { continue };
            result.files.push(file);
            let invalid = || format!("Could not parse {file}. Check the project manifest.");
            match file {
                "pyproject.toml" => {
                    let doc = text.parse::<toml::Table>().map_err(|_| invalid())?;
                    let project = doc.get("project");
                    result.pep621 = project.is_some();
                    let field = |key: &str| project?.get(key)?.as_str().map(str::to_owned);
                    let poetry = doc.get("tool").and_then(|t| t.get("poetry"));
                    result.project = field("name").or_else(|| Some(poetry?.get("name")?.as_str()?.to_owned()));
                    result.python = field("requires-python");
                    if let Some(deps) = project.and_then(|p| p.get("dependencies")?.as_array()) {
                        result.python_dependencies(deps.iter().filter_map(toml::Value::as_str));
                    }
                    if let Some(deps) = poetry.and_then(|p| p.get("dependencies")?.as_table()) {
                        result.poetry_dependencies = true;
                        if let Some(range) = deps.get("python").and_then(toml::Value::as_str) {
                            // Poetry's ^3.x permits later minors below 4.
                            result.python.get_or_insert_with(|| match range.strip_prefix("^3.") {
                                Some(minor) => format!(">=3.{minor},<4"),
                                None => range.to_owned(),
                            });
                        }
                        result.python_dependencies(deps.keys().map(String::as_str));
                    }
                }
                "requirements.txt" if result.uses_requirements() => result.python_dependencies(text.lines()),
                "Cargo.toml" => {
                    let doc = text.parse::<toml::Table>().map_err(|_| invalid())?;
                    if let Some(name) = doc.get("package").and_then(|p| p.get("name")?.as_str()) {
                        result.project.get_or_insert_with(|| name.to_owned());
                    }
                }
                "composer.json" | "firebase.json" => {
                    let doc: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
                    if !doc.is_object() { return Err(invalid()); }
                    if doc["require"].get("laravel/framework").is_some() {
                        result.dependencies.push("laravel");
                    }
                }
                _ => {}
            }
        }
        result.files.sort_unstable();
        Ok(result)
    }

    fn python_dependencies<'a>(&mut self, lines: impl Iterator<Item = &'a str>) {
        for line in lines {
            let package = line.trim().split(|c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c))
                .next().unwrap_or_default();
            for name in ["fastapi", "flask", "django", "uvicorn"] {
                if name.eq_ignore_ascii_case(package) && !self.dependencies.contains(&name) {
                    self.dependencies.push(name);
                }
            }
        }
    }
}

#[test]
fn manifests_recognize_packages_without_matching_comments_or_retaining_secrets() {
    let read = |text: &str| Manifests::scan(&Value::Null, |_| Ok(false), |file, _|
        Ok((file == "pyproject.toml").then(|| text.to_owned())));
    let facts = read("[project]\nname='api'\ndependencies=['FastAPI[standard]>=0.1'] # flask").unwrap();
    assert_eq!(facts.project.as_deref(), Some("api"));
    assert_eq!(facts.dependencies, ["fastapi"]);
    assert!(!read("token = private-value").unwrap_err().contains("private-value"));
}
