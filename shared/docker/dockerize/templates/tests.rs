//! Check generated Dockerfiles and project template constraints.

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
    let (builder, _) = recipe.dockerfile.split_once("FROM nginx:").unwrap();
    assert!(builder.contains("RUN npm run build\nRUN test -s '/app/public/site output/index.html'"));
    assert!(recipe.dockerfile.contains("\"/app/public/site output/\""));
    assert!(recipe
        .dockerfile
        .contains("try_files $uri $uri/ /index.html"));
    assert!(!recipe.dockerfile.contains("vite preview"));
    for pattern in ["**/.env*", "**/*.env", "**/.aws", "**/.git-credentials", "**/id_ed25519",
        "**/service-account*", "**/secrets.*", "**/auth.json"] {
        assert!(recipe.ignore.lines().any(|rule| rule == pattern), "{pattern}");
    }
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

#[test]
fn npm_install_has_source_when_hooks_or_local_dependencies_need_it() {
    for package in [r#"{"scripts":{"postinstall":"node setup.js"}}"#, r#"{"dependencies":{"lib":"file:./lib"}}"#] {
        let facts = detect(|_| Ok(false), |name, _| Ok((name == "package.json").then(|| package.into()))).unwrap();
        let (steps, _) = node_setup(&facts, DEFAULT_NODE, true).unwrap();
        assert!(steps.contains("COPY . .\nRUN npm install"));
        assert!(!steps.contains("node setup.js"));
    }
    let (steps, _) = node_setup(&project(true), DEFAULT_NODE, false).unwrap();
    assert!(steps.contains("RUN npm ci\nCOPY . ."));
}

#[test]
fn static_output_without_spa_fallback_can_have_named_pages_only() {
    let recipe = generate(&project(true), Mode::Production { output: "dist", spa: false },
        DEFAULT_NODE, false, None).unwrap();
    assert!(!recipe.dockerfile.contains("RUN test -s"));
}

#[test]
fn image_commands_reject_common_inline_credentials_without_echoing_them() {
    for arg in ["--requirepass", "--api-key=fixture", "DB_PASSWORD=fixture",
        "https://user:fixture@example.invalid", "tool --token fixture"] {
        let error = startup_json(&["app".into(), arg.into()]).unwrap_err();
        assert!(!error.contains("fixture"));
    }
    assert!(startup_json(&["app".into(), "--password-file".into(), "/run/secrets/db-password".into()]).is_ok());
    assert!(startup_json(&["npm".into(), "run".into(), "refresh-token".into()]).is_ok());
    assert!(startup_json(&["dotnet".into(), "--urls".into(), "http://0.0.0.0:5000".into()]).is_ok());
}
