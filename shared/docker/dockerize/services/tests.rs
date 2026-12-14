//! Check the real Add Server catalog and the generated build inputs without launching projects.

use super::*;
use crate::docker::dockerize::detect;

fn project(package: &str) -> Facts {
    detect(
        |name| Ok(name == "package-lock.json"),
        |name, _| Ok(match name {
            "package.json" => Some(package.into()),
            "package-lock.json" => Some(r#"{"lockfileVersion":3}"#.into()),
            _ => None,
        }),
    ).unwrap()
}

#[test]
fn all_add_server_presets_have_a_recipe_or_a_stack_handoff() {
    for preset in crate::modals::SERVER_TEMPLATES {
        let dependency = match preset.name {
            "Next.js" => "next", "Nuxt" => "nuxt", "Astro" => "astro",
            "SvelteKit" => "@sveltejs/kit", _ => "vite",
        };
        let package = serde_json::json!({
            "name":"fixture", "dependencies":{(dependency):"1"},
            "scripts":{"dev":"vite","develop":"strapi develop","start:dev":"nest start","storybook":"storybook dev"}
        });
        let mut facts = project(&package.to_string());
        facts.manifests.files.push("server.js");
        let launch = Launch::new(preset.command, preset.port);
        let Some(profile) = resolve(&facts, launch) else {
            assert!(matches!(preset.name, "React (Vite)" | "Vue (Vite)"), "{}", preset.name);
            templates::generate(&facts, templates::Mode::Development {
                startup: &templates::development_startup(preset.port), port: preset.port,
            }, templates::DEFAULT_NODE, false, None).unwrap();
            continue;
        };
        if profile.setup == Setup::Stack {
            assert!(matches!(preset.command, "npx supabase start" | "docker compose up"));
            continue;
        }
        assert_eq!(profile.port, preset.port, "{}", preset.name);
        let recipe = profile.generate(&facts, preset.port, &profile.startup(preset.port),
            if profile.setup == Setup::Npm { templates::DEFAULT_NODE } else { profile.base }, false, Some(Compose {
                image: "fixture:dev", published_port: 8080, expose_on_network: false,
            })).unwrap();
        assert!(recipe.dockerfile.starts_with("FROM "));
        assert!(recipe.dockerfile.contains(&format!("EXPOSE {}\n", preset.port)));
        assert!(recipe.compose.unwrap().contains(&format!("127.0.0.1:8080:{}", preset.port)));
        if profile.setup == Setup::Service {
            assert_eq!(recipe.ignore, "**\n");
            assert!(!recipe.dockerfile.contains("COPY "));
        }
    }
}

#[test]
fn standalone_scripts_do_not_require_a_package_manager() {
    let facts = detect(|file| Ok(matches!(file, "index.js" | "server.js")), |_, _| Ok(None)).unwrap();
    for (command, expected) in [
        ("node index.js", "node:24"), ("node server.js", "node:24"),
        ("python -m flask run", "python:"), ("uvicorn main:app", "python:"),
    ] {
        let profile = resolve(&facts, Launch::new(command, 8080)).unwrap();
        let file = profile.generate(&facts, 8080, &profile.startup(8080), profile.base, false, None).unwrap().dockerfile;
        assert!(file.starts_with(&format!("FROM {expected}")));
        assert!(!file.contains("RUN npm"));
    }
}

#[test]
fn poetry_lock_takes_priority_over_unlocked_project_install() {
    let facts = detect(|_| Ok(false), |name, _| Ok(match name {
        "pyproject.toml" => Some("[project]\ndependencies=['fastapi']".into()),
        "poetry.lock" => Some("[[package]]\nname='fastapi'\nversion='0.115.0'".into()),
        "requirements.txt" => Some("django\nuvicorn".into()),
        _ => None,
    })).unwrap();
    assert!(facts.manifests.has("requirements.txt"));
    assert_eq!(facts.manifests.dependencies, ["fastapi"]);
    let profile = resolve(&facts, Launch::default()).unwrap();
    assert_eq!(profile.name, "FastAPI");
    let steps = applications::python_setup(&facts, profile).unwrap();
    let (guard, _) = steps.split_once("poetry install --no-root --only main").unwrap();
    assert!(guard.contains("test -s poetry.lock && test -s pyproject.toml"));
    assert!(!steps.contains("-r requirements.txt"));
    assert!(steps.contains("PATH=/app/.venv/bin:$PATH"));
    assert!(steps.contains("RUN .venv/bin/python -m pip install --no-cache-dir uvicorn"));
    assert!(steps.contains("RUN test -x /app/.venv/bin/uvicorn"));
    let mut declared = facts;
    declared.manifests.dependencies.push("uvicorn");
    let steps = applications::python_setup(&declared, profile).unwrap();
    assert!(!steps.contains("pip install --no-cache-dir uvicorn"));
    assert!(steps.contains("RUN test -x /app/.venv/bin/uvicorn"));
}

#[test]
fn poetry_metadata_or_a_lock_alone_does_not_override_requirements() {
    for (project, lock) in [("[tool.poetry.dependencies]\nrequests='*'", false), ("[tool.ruff]", true)] {
        let facts = detect(|_| Ok(false), |file, _| Ok(match file {
            "pyproject.toml" => Some(project.into()),
            "poetry.lock" if lock => Some("fixture".into()),
            "requirements.txt" => Some("flask".into()),
            _ => None,
        })).unwrap();
        let profile = resolve(&facts, Launch::default()).unwrap();
        assert_eq!(profile.name, "Flask");
        assert!(applications::python_setup(&facts, profile).unwrap().contains("-r requirements.txt"));
    }
}

#[test]
fn python_manifest_selects_an_api_without_a_saved_command() {
    let facts = detect(|file| Ok(file == "main.py"), |file, _| Ok(
        (file == "requirements.txt").then(|| "fastapi==0.115.0\nuvicorn".into())
    )).unwrap();
    let profile = resolve(&facts, Launch::default()).unwrap();
    let recipe = profile.generate(&facts, 8123, &profile.startup(8123), profile.base, false, None).unwrap();
    assert!(recipe.dockerfile.contains("-r requirements.txt"));
    let alternate = profile.generate(&facts, 8123, &profile.startup(8123), "python:3.13-slim", false, None).unwrap();
    assert!(alternate.dockerfile.starts_with("FROM python:3.13-slim\n"));
    assert!(alternate.dockerfile.contains("RUN python -m pip"));
    assert!(recipe.dockerfile.contains(r#"CMD ["uvicorn","main:app","--host","0.0.0.0","--port","8123"]"#));
    assert!(profile.generate(&facts, 8123, r#"["oops\nFROM bad"]"#, profile.base, false, None).is_err());
}

#[test]
fn missing_npm_script_blocks_build_but_reviewed_alternatives_work() {
    let facts = project(r#"{"scripts":{"storybook":" ","preview":"vite preview"}}"#);
    let profile = resolve(&facts, Launch::new("npm run storybook", 6006)).unwrap();
    let generate = |startup: &str| profile.generate(&facts, 6006, startup, "24", false, None);
    assert!(generate(&profile.startup(6006)).unwrap_err().contains("storybook"));
    assert!(generate(r#"["npm","run","preview"]"#).is_ok());
    assert!(generate(r#"["npm","start"]"#).is_err());
    assert!(generate(r#"["node","custom.js"]"#).is_ok());
}

#[test]
fn uv_projects_require_a_current_lock_and_use_the_project_environment() {
    let facts = detect(|_| Ok(false), |name, _| Ok(match name {
        "pyproject.toml" => Some("[project]\ndependencies=['fastapi','uvicorn']".into()),
        "uv.lock" => Some("version = 1".into()),
        "requirements.txt" => Some("fastapi".into()),
        _ => None,
    })).unwrap();
    let profile = resolve(&facts, Launch::default()).unwrap();
    let steps = applications::python_setup(&facts, profile).unwrap();
    assert!(steps.contains("uv sync --locked"));
    assert!(steps.contains("ENV PATH=/app/.venv/bin:$PATH"));
    assert!(!steps.contains("-r requirements.txt"));
    let mut conflict = facts;
    conflict.manifests.files.push("poetry.lock");
    assert!(applications::python_setup(&conflict, profile).is_err());
}

#[test]
fn node_checks_the_reviewed_entry_file() {
    let facts = detect(|file| Ok(file == "index.js"), |_, _| Ok(None)).unwrap();
    let profile = resolve(&facts, Launch::new("node server.js", 3000)).unwrap();
    let generate = |cmd: &str| profile.generate(&facts, 3000, cmd, profile.base, false, None);
    assert!(generate(&profile.startup(3000)).is_err_and(|e| e.contains("Missing server.js")));
    let file = generate(r#"["node","index.js"]"#).unwrap().dockerfile;
    let (before, after) = file.split_once("RUN test -f index.js").unwrap();
    assert!(before.contains("COPY . ."));
    assert!(after.contains(r#"CMD ["node","index.js"]"#));
}

#[test]
fn python_profiles_respect_whole_minor_ranges_and_leave_patch_pins_for_review() {
    for (range, base) in [
        (">=3.10, <4", "python:3.12-slim"),
        (">=3.13.0,<3.14", "python:3.13-slim"),
        (">=3.10, <3.12, !=3.11.*", "python:3.10-slim"),
        ("==3.11.*", "python:3.11-slim"),
        ("==3.11.4", ""),
        (">=3.14,<3.12", ""),
    ] {
        let manifest = format!("[project]\nrequires-python='{range}'\ndependencies=['flask']");
        let facts = detect(|_| Ok(false), |file, _| {
            Ok((file == "pyproject.toml").then(|| manifest.clone()))
        }).unwrap();
        let profile = resolve(&facts, Launch::default()).unwrap();
        assert_eq!(profile.base, base, "{range}");
        let generate = |image| profile.generate(&facts, 5000, &profile.startup(5000), image, false, None);
        assert_eq!(generate(base).is_ok(), !base.is_empty());
        assert!(generate("python:3.11.4-slim").is_ok());
    }
}

#[test]
fn legacy_poetry_metadata_supplies_missing_project_defaults() {
    let poetry = "[tool.poetry]\nname='web-api'\n[tool.poetry.dependencies]\npython='^3.13'\nfastapi='*'";
    for (prefix, name, image) in [
        ("", "web-api", "python:3.13-slim"),
        ("[project]\nname='web'\nrequires-python='>=3.14'\n", "web", "python:3.14-slim"),
    ] {
        let facts = detect(|_| Ok(false), |file, _| Ok(match file {
            "pyproject.toml" => Some(format!("{prefix}{poetry}")),
            "poetry.lock" => Some("fixture".into()),
            _ => None,
        })).unwrap();
        assert_eq!(facts.manifests.project.as_deref(), Some(name));
        let profile = resolve(&facts, Launch::default()).unwrap();
        assert_eq!(profile.name, "FastAPI");
        assert_eq!(profile.base, image);
    }
}

#[test]
fn unlocked_poetry_projects_install_main_dependencies() {
    let manifest = "[tool.poetry.dependencies]\nflask='*'\nrequests='*'";
    let facts = detect(|_| Ok(false), |file, _| {
        Ok((file == "pyproject.toml").then(|| manifest.into()))
    }).unwrap();
    let profile = resolve(&facts, Launch::default()).unwrap();
    let steps = applications::python_setup(&facts, profile).unwrap();
    assert!(steps.contains("poetry install --no-root --only main"));
    assert!(!steps.contains("test -s poetry.lock"));
}

#[test]
fn custom_npm_script_uses_dependencies_without_copying_saved_command() {
    let mut facts = project(r#"{"scripts":{"serve":"node app.js"}}"#);
    let launch = Launch::new("npm run serve", 8123);
    let profile = resolve(&facts, launch).unwrap();
    assert_eq!(profile.startup(8123), "[]");
    let generate = |startup| profile.generate(&facts, 8123, startup, "24", false, None);
    assert!(generate("[]").is_err());
    assert!(generate(r#"["npm","run"]"#).is_err());
    assert!(generate(r#"["npm","run","--silent"]"#).is_err());
    assert!(generate(r#"["npm","run","serve","--","--port","8123"]"#).is_ok());
    assert!(generate(r#"["npm","run","missing"]"#).is_err());
    let recipe = generate(r#"["npm","run","serve"]"#).unwrap();
    assert!(recipe.dockerfile.contains("RUN npm ci"));
    assert!(recipe.dockerfile.contains(r#"CMD ["npm","run","serve"]"#));
    facts.existing_compose = true;
    assert!(resolve(&facts, launch).is_none());
    facts.existing_compose = false;
    facts.manifests.workspace = true;
    assert!(resolve(&facts, launch).is_none());
}

#[test]
fn dotnet_build_is_reused_at_startup() {
    let facts = project("{}");
    let profile = resolve(&facts, Launch::new("dotnet watch run", 5000)).unwrap();
    let recipe = profile.generate(&facts, 5000, &profile.startup(5000), profile.base, false, None).unwrap();
    assert!(recipe.dockerfile.contains("RUN dotnet build"));
    assert!(recipe.dockerfile.contains(r#"CMD ["dotnet","run","--no-build","#));
    assert!(!recipe.dockerfile.contains("dotnet publish"));
}

#[test]
fn caddyfile_detects_the_application_recipe_without_a_saved_command() {
    let facts = detect(|file| Ok(file == "Caddyfile"), |_, _| Ok(None)).unwrap();
    let profile = resolve(&facts, Launch::default()).unwrap();
    let file = profile.generate(&facts, profile.port, &profile.startup(profile.port),
        profile.base, false, None).unwrap().dockerfile;
    assert!(file.starts_with("FROM caddy:2\n"));
    assert!(file.contains("EXPOSE 80"));
    assert!(file.contains(r#"CMD ["caddy","run","--config","/app/Caddyfile"]"#));
}

#[test]
fn npm_start_guards_the_fallback_entry_only_without_a_script() {
    let mut facts = project("{}");
    facts.manifests.files.push("server.js");
    let profile = resolve(&facts, Launch::new("npm start", 3000)).unwrap();
    let generate = |facts: &Facts| profile.generate(facts, 3000, &profile.startup(3000), "24", false, None);
    assert!(generate(&facts).unwrap().dockerfile.contains("RUN test -f server.js"));
    facts.manifests.files.retain(|file| *file != "server.js");
    assert!(generate(&facts).unwrap_err().contains("Missing server.js"));
    facts.manifests.scripts.insert("start".into());
    assert!(!generate(&facts).unwrap().dockerfile.contains("RUN test -f server.js"));
}
