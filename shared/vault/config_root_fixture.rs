use super::*;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
};

fn private_fixture() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

fn selected(path: &Path) -> io::Result<ConfigRootResolution> {
    ConfigRoot::resolve(Some(path.as_os_str()), None)
}

fn resolved(path: &Path) -> ConfigRoot {
    let ConfigRootResolution::Resolved(root) = selected(path).unwrap() else {
        panic!("expected a disposable trusted directory");
    };
    root
}

#[test]
fn lexical_selection_preserves_absent_relative_and_absolute_precedence() {
    assert_eq!(
        linux_config_home(None, Some(OsStr::new("/home/demo"))),
        Some("/home/demo/.config".into())
    );
    assert_eq!(
        linux_config_home(Some(OsStr::new("relative")), Some(OsStr::new("/home/demo"))),
        Some("/home/demo/.config".into())
    );
    assert_eq!(
        linux_config_home(
            Some(OsStr::new("/override/../explicit")),
            Some(OsStr::new("/home/demo"))
        ),
        Some("/override/../explicit".into())
    );
    assert!(matches!(
        ConfigRoot::resolve(
            Some(OsStr::new("relative")),
            Some(OsStr::new("also-relative"))
        )
        .unwrap(),
        ConfigRootResolution::NoAbsoluteSelection
    ));
}

#[test]
fn missing_first_use_creates_nothing_and_never_probes_alternate_home() {
    let fixture = private_fixture();
    let home_root = fixture.path().join(".config");
    fs::create_dir(&home_root).unwrap();
    let result =
        |xdg: &Path| ConfigRoot::resolve(Some(xdg.as_os_str()), Some(fixture.path().as_os_str()));
    assert!(matches!(
        result(Path::new("relative")).unwrap(),
        ConfigRootResolution::Resolved(_)
    ));
    assert!(!home_root.join("server-launcher").exists());
    let missing = fixture.path().join("not-created/xdg");
    assert!(matches!(
        result(&missing).unwrap(),
        ConfigRootResolution::MissingRoot
    ));
    assert!(!missing.parent().unwrap().exists());
    assert!(result(&missing.join("../blocked")).is_err());
    let dangling = fixture.path().join("dangling");
    symlink(&missing, &dangling).unwrap();
    assert!(result(&dangling).is_err());
}

#[test]
fn a_legacy_root_alias_keeps_its_lexical_spelling_but_is_not_a_trusted_root() {
    let fixture = private_fixture();
    let alias = fixture.path().join("alias");
    let real = fixture.path().join("real");
    fs::create_dir(&real).unwrap();
    fs::create_dir(real.join("server-launcher")).unwrap();
    symlink(&real, &alias).unwrap();
    assert_eq!(
        linux_config_home(Some(alias.as_os_str()), None),
        Some(alias.clone())
    );
    assert!(fs::metadata(&alias).unwrap().is_dir());
    assert!(selected(&alias).is_err());
    assert!(selected(&alias.join("server-launcher")).is_err());
}

#[test]
fn peer_writable_root_or_ancestor_and_nondirectories_are_blocked() {
    let fixture = private_fixture();
    let shared = fixture.path().join("shared");
    fs::create_dir(&shared).unwrap();
    let child = shared.join("child");
    fs::create_dir(&child).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(selected(&shared).is_err());
    assert!(selected(&child).is_err());
    assert!(selected(&shared.join("absent")).is_err());
    let ordinary = fixture.path().join("ordinary");
    fs::write(&ordinary, b"disposable ordinary file").unwrap();
    assert!(selected(&ordinary).is_err());
    assert!(selected(&ordinary.join("absent")).is_err());
}

#[test]
fn existing_safe_root_rejects_identity_drift_even_if_decoy_is_inactive() {
    let fixture = private_fixture();
    let path = fixture.path().join("xdg");
    fs::create_dir(&path).unwrap();
    let root = resolved(&path);
    assert!(matches!(
        root.cold_profile().unwrap(),
        ColdProfile::Inactive(_)
    ));

    fs::rename(&path, fixture.path().join("previous-root")).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(root.recheck().is_err());
    assert!(root.cold_profile().is_err());
    assert!(matches!(
        resolved(&path).cold_profile().unwrap(),
        ColdProfile::Inactive(_)
    ));
}

#[test]
fn legacy_checks_hold_the_root_reservation_and_never_open_settings_or_follow_profile_links() {
    let fixture = private_fixture();
    let root = resolved(fixture.path());
    let profile = fixture.path().join("server-launcher");
    assert!(matches!(
        root.cold_profile().unwrap(),
        ColdProfile::Inactive(_)
    ));
    assert!(!profile.exists());
    fs::create_dir(&profile).unwrap();
    fs::set_permissions(&profile, fs::Permissions::from_mode(0o755)).unwrap();
    // Absent namespace does not touch the existing historical settings alias.
    symlink("absent-fixture-legacy", profile.join("servers.json")).unwrap();
    let ColdProfile::Inactive(allowed) = root.cold_profile().unwrap() else {
        panic!("compatible inactive directory rejected");
    };
    let competing = File::open(fixture.path()).unwrap();
    assert!(
        matches!(competing.try_lock().map_err(io::Error::from), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
    );
    drop(allowed);
    competing.try_lock().unwrap();
    drop(competing);
    let new_name = fixture.path().join("renamed-profile");
    fs::rename(&profile, &new_name).unwrap();
    symlink(&new_name, &profile).unwrap();
    assert!(root.cold_profile().is_err());
}

#[test]
fn damaged_or_dangling_vault_namespace_never_allows_ambient_legacy() {
    let fixture = private_fixture();
    let profile = fixture.path().join("server-launcher");
    let vault = profile.join(".launcher-vault");
    fs::create_dir(&profile).unwrap();
    fs::set_permissions(&profile, fs::Permissions::from_mode(0o700)).unwrap();
    let root = resolved(fixture.path());
    assert!(matches!(
        root.cold_profile().unwrap(),
        ColdProfile::Inactive(_)
    ));
    symlink("dangling-vault-fixture", &vault).unwrap();
    assert!(root.cold_profile().is_err());
    fs::remove_file(&vault).unwrap();
    fs::create_dir(&vault).unwrap();
    fs::set_permissions(&vault, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(root.cold_profile().is_err());
    assert_eq!(fs::read_dir(&vault).unwrap().count(), 0);
}
