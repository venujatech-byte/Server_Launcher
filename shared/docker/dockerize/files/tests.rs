//! Verify reviewed local file replacements and temporary recipe cleanup.

use super::*;

#[test]
fn exclusive_creation_preserves_files_added_after_review() {
    let root = tempfile::tempdir().unwrap();
    let review =
        WriteReview::prepare(root.path(), Asset::Dockerfile, "FROM scratch\n".into()).unwrap();
    fs::write(root.path().join("Dockerfile"), "FROM alpine\n").unwrap();
    assert!(review.apply(true).is_err());
    assert_eq!(
        fs::read_to_string(root.path().join("Dockerfile")).unwrap(),
        "FROM alpine\n"
    );
    WriteReview::prepare(root.path(), Asset::Ignore, "node_modules\n".into())
        .unwrap()
        .apply(false)
        .unwrap();
    assert_eq!(
        fs::read_to_string(root.path().join(".dockerignore")).unwrap(),
        "node_modules\n"
    );
}

#[test]
fn replacement_requires_review_and_unchanged_source() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("compose.yaml");
    fs::write(&path, "services: {}\n").unwrap();
    let prepare = || {
        WriteReview::prepare(root.path(), Asset::Compose, "services:\n  app: {}\n".into())
            .unwrap()
    };
    let review = prepare();
    assert!(review.diff().unwrap().contains("-services: {}\n+services:"));
    assert!(review.apply(false).is_err());
    fs::write(&path, "services: {other: {}}\n").unwrap();
    assert!(review.apply(true).is_err());
    prepare().apply(true).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "services:\n  app: {}\n");
}

#[test]
fn save_preserves_alternate_files_created_after_review() {
    let root = tempfile::tempdir().unwrap();
    for (asset, alternate) in [
        (Asset::Compose, "compose.yml"),
        (Asset::Ignore, Asset::RecipeIgnore.name()),
    ] {
        let review = WriteReview::prepare(root.path(), asset, "proposed\n".into()).unwrap();
        let path = root.path().join(alternate);
        fs::write(&path, "existing\n").unwrap();
        assert!(review.apply(false).is_err());
        assert!(!root.path().join(asset.name()).exists());
        assert_eq!(fs::read_to_string(path).unwrap(), "existing\n");
    }
}

#[test]
fn temporary_recipes_are_removed_with_their_owner() {
    let recipe = Recipe {
        dockerfile: "FROM scratch\n".into(),
        ignore: "private\n".into(),
        compose: None,
        warning: None,
    };
    let temp = TempRecipe::new(&recipe).unwrap();
    let path = temp.directory().to_owned();
    assert_eq!(
        fs::read_to_string(path.join("Dockerfile")).unwrap(),
        recipe.dockerfile
    );
    assert_eq!(
        fs::read_to_string(path.join("Dockerfile.dockerignore")).unwrap(),
        recipe.ignore
    );
    drop(temp);
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn linked_existing_file_cannot_be_reviewed() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("original"), "original").unwrap();
    std::os::unix::fs::symlink("original", root.path().join("Dockerfile")).unwrap();
    assert!(WriteReview::prepare(root.path(), Asset::Dockerfile, "changed".into()).is_err());
}

#[test]
fn ignore_saves_preserve_private_paths_and_do_not_duplicate_rules() {
    for asset in [Asset::Ignore, Asset::RecipeIgnore] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(asset.name());
        fs::write(&path, "internal/\n!.env").unwrap();
        let prepare = || WriteReview::prepare(root.path(), asset, "**/.env*\n".into()).unwrap();
        assert!(prepare().apply(false).is_err());
        prepare().apply(true).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "internal/\n!.env\n**/.env*\n");
        assert!(prepare().diff().is_none());
        assert!(asset.proposal(Some(&"x".repeat(65536)), "**\n".into()).is_err());
    }
}
