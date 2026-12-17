use super::super::cold_startup::{ProtectedSaveFailure, ProtectedStartup};
use super::{active_for_save, Fixture, PHRASE, VALID};
use crate::config::ConfigFile;
use std::{fs, path::PathBuf};

// No native window, autostart, workers or credential provider. Only the
// original legacy sink is substituted; the dispatcher below is the exact
// method compiled into the actual LauncherApp.
struct LauncherApp {
    settings_storage: AppSettingsStorage,
    ordinary_path: PathBuf,
    legacy_calls: usize,
}

include!("settings_write_dispatch.rs");

impl LauncherApp {
    fn save_legacy_candidate(&mut self, cfg: &mut ConfigFile) -> Result<(), String> {
        self.settings_storage.reserve_legacy_write(&self.ordinary_path)?;
        self.legacy_calls += 1;
        cfg.save_to_file(&self.ordinary_path)
    }
}

fn protected_app(fixture: &Fixture) -> LauncherApp {
    LauncherApp {
        settings_storage: AppSettingsStorage::Protected(active_for_save(fixture, PHRASE)),
        ordinary_path: fixture.legacy(),
        legacy_calls: 0,
    }
}

fn try_legacy_effect(app: &LauncherApp, witness: &std::path::Path) -> Result<(), String> {
    app.require_legacy_settings_access()?;
    fs::write(witness, b"legacy operation").map_err(|error| error.to_string())
}

fn typed_snapshot(app: &LauncherApp) -> &ConfigFile {
    assert!(!app.settings_storage.is_legacy());
    let AppSettingsStorage::Protected(settings) = &app.settings_storage else {
        panic!("expected the protected storage variant");
    };
    settings
        .config()
        .expect("fixture needs an admitted protected DTO")
}

#[test]
fn key_only_host_changes_round_trip_without_releasing_legacy_access() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut app = protected_app(&fixture);
    assert_eq!(app.legacy_settings_mode(), Ok(false));
    assert!(app.require_legacy_settings_access().is_err());
    let mut draft = typed_snapshot(&app).clone();
    let mut added = draft.ssh_hosts[0].clone();
    added.id = "key-only".into();
    added.key_path = "/unused/private-key".into();
    added.use_agent = true;
    draft.ssh_hosts.push(added);
    app.save_candidate(&mut draft).unwrap();
    draft.ssh_hosts[1].name = "Updated".into();
    draft.ssh_hosts.remove(0);
    app.save_candidate(&mut draft).unwrap();
    let expected = fs::read(fixture.active()).unwrap();

    draft.ssh_hosts[0].password = "not-allowed".into();
    assert!(app.save_candidate(&mut draft).is_err());
    draft.ssh_hosts[0].password.clear();
    draft.ssh_hosts[0].rdp.as_mut().unwrap().credential_ref = Some("unavailable".into());
    assert!(app.save_candidate(&mut draft).is_err());
    assert_eq!(fs::read(fixture.active()).unwrap(), expected);
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
    assert_eq!(app.legacy_calls, 0);
    drop(app);
    let reopened = active_for_save(&fixture, PHRASE);
    let [host] = reopened.config().unwrap().ssh_hosts.as_slice() else {
        panic!("Expected only the new SSH host.");
    };
    assert_eq!(host.name, "Updated");
    assert!(host.use_agent && host.password.is_empty());
    assert!(host.rdp.as_ref().unwrap().credential_ref.is_none());
}

#[test]
fn actual_dispatch_acknowledges_and_publishes_only_the_protected_dto() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut app = protected_app(&fixture);
    let before = fs::read(fixture.active()).unwrap();

    let mut candidate = typed_snapshot(&app).clone();
    candidate.theme = Some("light".into());
    candidate.journal_refresh_interval = Some(17);
    app.save_candidate(&mut candidate).unwrap();
    assert_eq!(candidate.journal_refresh_interval, Some(17));
    assert_eq!(candidate.theme.as_deref(), Some("light"));
    assert_eq!(app.legacy_calls, 0);
    assert_ne!(fs::read(fixture.active()).unwrap(), before);
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
    drop(app);

    let opened = active_for_save(&fixture, PHRASE);
    // The actual reopened DTO matches the one acknowledged to the caller.
    assert_eq!(
        serde_json::to_value(opened.config().unwrap()).unwrap(),
        serde_json::to_value(&candidate).unwrap(),
    );
}

#[test]
fn actual_dispatch_rejects_credentials_before_legacy_or_protected_io() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut app = protected_app(&fixture);
    let before = fs::read(fixture.active()).unwrap();
    let mut candidate = typed_snapshot(&app).clone();
    candidate.ssh_hosts[0].password = "synthetic unsaved fixture input".into();
    assert_eq!(
        app.save_candidate(&mut candidate).unwrap_err(),
        "These settings cannot be saved in the protected vault.",
    );
    assert_eq!(
        candidate.ssh_hosts[0].password,
        "synthetic unsaved fixture input"
    );
    assert_eq!(app.legacy_calls, 0);
    assert_eq!(fs::read(fixture.active()).unwrap(), before);
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
    assert!(!fixture.stage().join(".settings-save-pending").exists());
    assert_eq!(typed_snapshot(&app).theme.as_deref(), Some("gtk4"));

    candidate.ssh_hosts[0].password.clear();
    candidate.theme = Some("light".into());
    app.save_candidate(&mut candidate).unwrap();
    assert_eq!(app.legacy_calls, 0);
}

#[test]
fn actual_dispatch_does_not_retry_or_fall_back_after_unconfirmed_write() {
    let fixture = Fixture::new(VALID);
    fixture.promote_fixture(PHRASE, PHRASE).unwrap();
    let mut app = protected_app(&fixture);
    let before = fs::read(fixture.active()).unwrap();
    let witness = fixture.stage().join("independent-legacy-effect");
    assert_eq!(
        try_legacy_effect(&app, &witness).unwrap_err(),
        "This operation is not available while settings are protected."
    );
    assert!(!witness.exists());
    let pending = fixture.stage().join(".settings-save-pending");
    fs::write(&pending, b"disposable pre-confirmation evidence").unwrap();

    let mut candidate = typed_snapshot(&app).clone();
    candidate.theme = Some("light".into());
    candidate.journal_refresh_interval = Some(17);
    assert_eq!(
        app.save_candidate(&mut candidate).unwrap_err(),
        PROTECTED_REOPEN
    );
    // No confirmation means the caller's draft is untouched and not treated
    // as the committed DTO. Remove the test obstacle by a preserving rename;
    // the retired app must still not attempt another write.
    assert_eq!(candidate.journal_refresh_interval, Some(17));
    assert!(
        matches!(&app.settings_storage, AppSettingsStorage::Protected(settings) if settings.config().is_none())
    );
    assert_eq!(app.legacy_settings_mode().unwrap_err(), PROTECTED_REOPEN);
    let preserved = fixture.stage().join("test-preserved-evidence");
    fs::rename(&pending, &preserved).unwrap();
    assert_eq!(
        app.save_candidate(&mut candidate).unwrap_err(),
        PROTECTED_REOPEN
    );
    assert!(!pending.exists());
    assert_eq!(
        try_legacy_effect(&app, &witness).unwrap_err(),
        PROTECTED_REOPEN
    );
    assert!(!witness.exists());
    assert_eq!(app.legacy_calls, 0);
    assert_eq!(
        fs::read(&preserved).unwrap(),
        b"disposable pre-confirmation evidence"
    );
    assert_eq!(fs::read(fixture.active()).unwrap(), before);
    assert_eq!(fs::read(fixture.legacy()).unwrap(), VALID);
}

#[test]
fn actual_dispatch_keeps_legacy_route_for_unactivated_state() {
    let fixture = Fixture::new(VALID);
    let mut app = LauncherApp {
        settings_storage: AppSettingsStorage::Legacy(None),
        ordinary_path: fixture.legacy(),
        legacy_calls: 0,
    };
    assert!(app.settings_storage.is_legacy());
    let witness = fixture.legacy().with_file_name("independent-legacy-effect");
    try_legacy_effect(&app, &witness).unwrap();
    assert_eq!(fs::read(witness).unwrap(), b"legacy operation");
    let mut candidate = fixture.ordinary_legacy_settings().unwrap();
    candidate.theme = Some("light".into());
    app.save_candidate(&mut candidate).unwrap();
    assert_eq!(app.legacy_calls, 1);
    assert_eq!(
        fixture.ordinary_legacy_settings().unwrap().theme.as_deref(),
        Some("light")
    );
    assert!(!fixture.stage().exists());
}

#[test]
fn first_save_lease_survives_failed_retry_and_closes_with_the_app() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join("server-launcher");
    let path = profile.join("servers.json");
    let mut app = LauncherApp {
        settings_storage: AppSettingsStorage::Legacy(None),
        ordinary_path: path.clone(),
        legacy_calls: 0,
    };
    let mut cfg = ConfigFile::default();
    assert!(!profile.exists());
    app.save_candidate(&mut cfg).unwrap();
    let directory = fs::File::open(&profile).unwrap();
    assert!(directory.try_lock().is_err());
    let original = fs::read(&path).unwrap();
    let busy = profile.join(".launcher-vault");
    fs::create_dir(&busy).unwrap();
    assert!(app.save_candidate(&mut cfg).is_err());
    assert_eq!(app.legacy_calls, 1);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(directory.try_lock().is_err());
    fs::remove_dir(&busy).unwrap();
    cfg.theme = Some("gtk4".into());
    app.save_candidate(&mut cfg).unwrap();
    assert!(directory.try_lock().is_err());
    drop(app);
    directory.try_lock().unwrap();
    drop(directory);
    assert_eq!(ConfigFile::try_load_from_file(&path).unwrap().theme, cfg.theme);
}
