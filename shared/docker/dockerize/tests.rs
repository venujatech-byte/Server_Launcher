//! Covers Dockerize metadata, project layout and package manager detection.

use super::backend::*;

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

#[test]
fn changes_to_npm_inputs_invalidate_the_review_even_when_the_framework_matches() {
    let detect = |package, lock| fixture(&[("package.json", package), ("package-lock.json", lock)]);
    let lock = r#"{"lockfileVersion":3}"#;
    let updated = VITE.replace("^7.0.0", "^7.1.0");
    let initial = detect(VITE, lock);
    assert_ne!(initial, detect(&updated, lock));
    assert_ne!(initial, detect(VITE, r#"{"lockfileVersion":3,"packages":{}}"#));
    assert_eq!(initial, detect(VITE, lock));
}

#[test]
fn queued_ssh_recipe_requires_the_reviewed_folder_and_metadata() {
    let facts = fixture(&[("package.json", VITE)]);
    let check = |path: &str, now| facts.verify_remote("/project ", (path.into(), now));
    assert!(check("/project ", facts.clone()).is_ok());
    assert!(check("/project", facts.clone()).is_err());
    assert!(check("/project ", fixture(&[("package.json", "{}")])).is_err());
}

#[test]
fn edits_to_language_locks_invalidate_review() {
    for file in ["uv.lock", "poetry.lock", "Gemfile.lock", "mix.lock", "Cargo.lock", "composer.lock", "go.sum"] {
        assert_ne!(fixture(&[(file, "before")]), fixture(&[(file, "after")]), "{file}");
    }
}

#[test]
fn an_unknown_manager_cannot_fall_back_to_an_npm_lock() {
    for manager in [r#""other@1""#, "null", "false", r#""""#] {
        let package = format!(r#"{{"packageManager":{manager},"scripts":{{"dev":"vite"}},"dependencies":{{"vite":"7"}}}}"#);
        let facts = fixture(&[("package.json", &package), ("package-lock.json", r#"{"lockfileVersion":3}"#)]);
        assert_eq!(facts.lock, LockStatus::Conflicting);
        assert_eq!(facts.manager, None);
        assert!(facts.manual_reason.is_some());
    }
}

#[test]
fn review_keeps_script_names_without_their_commands() {
    let package = r#"{"dependencies":{"vite":"7"},"scripts":{"build":"TOKEN=fixture-value vite build --ssr","dev":"TOKEN=fixture-value vite"}}"#;
    let facts = fixture(&[("package.json", package)]);
    assert!(facts.manifests.scripts.contains("dev") && facts.manifests.scripts.contains("build"));
    assert!(facts.manual_reason.unwrap().contains("Server-rendered"));
    assert!(!format!("{facts:?}").contains("fixture-value"));
}
