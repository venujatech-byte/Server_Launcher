//! Regression tests for archive contents, path rules, and exclusions.

use super::*;

#[test]
fn manifest_rejects_unsafe_names_and_filters_common_secrets() {
    for path in [
        "../Dockerfile",
        "/Dockerfile",
        "nested/../Dockerfile",
        "a\\b",
    ] {
        assert!(!safe_path(Path::new(path)), "{path}");
    }
    assert!(safe_path(Path::new("source files/Dockerfile")));
    for name in [
        ".env.production",
        ".git",
        "node_modules",
        "dist",
        ".aws",
        "secrets.json",
        "private.pem",
    ] {
        assert!(excluded_name(name), "{name}");
    }
    assert!(!excluded_name("Dockerfile"));
    assert!(contains_private_key(
        b"something\n-----BEGIN OPENSSH PRIVATE KEY-----\n"
    ));
}

#[test]
fn ignore_rules_apply_before_upload_and_honor_ordered_exceptions() {
    let rules = parse_ignore("**/*.log\nprivate/\n!private/example.txt").unwrap();
    assert!(ignored(&rules, "a/b/trace.log"));
    assert!(ignored(&rules, "trace.log"));
    assert!(ignored(&rules, "private/token.txt"));
    assert!(!ignored(&rules, "private/example.txt"));
    assert!(parse_ignore("[ab].txt").is_err());
}

#[test]
fn manual_upload_archives_the_effective_ignore_rules_used_by_review() {
    let root = tempfile::tempdir().unwrap();
    let ignore = "Dockerfile.dockerignore";
    for (name, text) in [
        ("Dockerfile", "FROM scratch\n"),
        (".dockerignore", "included.txt\n"),
        (ignore, "excluded.txt\n"),
        ("excluded.txt", "do not upload\n"),
        ("included.txt", "upload\n"),
    ] {
        fs::write(root.path().join(name), text).unwrap();
    }
    let upload = Manifest::review(root.path(), "Dockerfile", &AtomicBool::new(false)).unwrap();
    assert_eq!(
        upload.files,
        [".dockerignore", "Dockerfile", ignore, "included.txt"]
    );
    fs::write(root.path().join(ignore), "included.txt\n").unwrap();
    let output = Command::new("tar")
        .args(["-xOf", "-", "./Dockerfile.dockerignore"])
        .stdin(Stdio::from(upload.open().unwrap()))
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"excluded.txt\n");
}

#[test]
fn generated_upload_keeps_project_files_and_respects_existing_exclusions() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("Dockerfile"), "FROM alpine\n").unwrap();
    fs::write(root.path().join(".dockerignore"), "personal.txt\n").unwrap();
    for name in ["personal.txt", ".env.local", "main.js"] {
        fs::write(root.path().join(name), "fixture data\n").unwrap();
    }
    let recipe = super::super::dockerize_templates::Recipe {
        dockerfile: "FROM scratch\n".into(),
        ignore: "**/.env*\n".into(),
        compose: None,
        warning: None,
    };
    let upload =
        Manifest::review_recipe(root.path(), &recipe, &AtomicBool::new(false)).unwrap();
    assert_eq!(
        upload.files,
        ["Dockerfile", "Dockerfile.dockerignore", "main.js"]
    );
    assert_eq!(upload.preview, recipe.dockerfile);
    assert_eq!(
        fs::read_to_string(root.path().join("Dockerfile")).unwrap(),
        "FROM alpine\n"
    );
    assert_eq!(
        fs::read_to_string(root.path().join(".dockerignore")).unwrap(),
        "personal.txt\n"
    );
}

#[cfg(unix)]
#[test]
fn manifest_stops_before_archiving_a_symlink() {
    let root = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("/missing", root.path().join("link")).unwrap();
    let result = Manifest::review(root.path(), "Dockerfile", &AtomicBool::new(false));
    assert!(result.err().unwrap().contains("Remove the link"));
}
