//! Headless interaction with the exact cold Data & Backup panel and F916.
use super::{
    active_for_save, automatic_fixture, backup, load,
    panel::{ColdRestorePanel, RestoreOutcome},
    prepare_credential_free_settings, pristine, Fixture, RestoreOperation, INCOMING, PHRASE,
    NEW_FACTOR, SOURCE_PHRASE, VALID, WRONG,
};
use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, Rect, Shape};
use std::{fs::{self, File}, time::{Duration, Instant}};

fn clock_id() -> egui::Id {
    egui::Id::new("synthetic-restore-clock")
}

fn draw(
    ctx: &egui::Context,
    panel: &mut ColdRestorePanel,
    focused: bool,
    events: Vec<Event>,
) -> FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(550.0, 450.0))),
            focused,
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(now) = ctx.data(|d| d.get_temp::<Instant>(clock_id())) {
                    panel.show_with_clock(ui, || now);
                } else {
                    panel.show(ui);
                }
            });
        },
    )
}

fn text_rect(output: &FullOutput, label: &str) -> Option<Rect> {
    output.shapes.iter().find_map(|item| match &item.shape {
        Shape::Text(text) if text.galley.text() == label => {
            Some(text.galley.rect.translate(text.pos.to_vec2()))
        }
        _ => None,
    })
}

fn click(ctx: &egui::Context, panel: &mut ColdRestorePanel, label: &str) -> FullOutput {
    let output = draw(ctx, panel, true, vec![]);
    let pos = text_rect(&output, label)
        .unwrap_or_else(|| panic!("cannot find {label}"))
        .center();
    let event = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw(
        ctx,
        panel,
        true,
        vec![Event::PointerMoved(pos), event(true)],
    );
    draw(ctx, panel, true, vec![event(false)])
}

fn type_factor(ctx: &egui::Context, panel: &mut ColdRestorePanel, factor: &str) -> FullOutput {
    click(ctx, panel, "Backup passphrase");
    draw(ctx, panel, true, vec![Event::Text(factor.to_owned())])
}

fn key(code: Key) -> Vec<Event> {
    vec![Event::Key {
        key: code,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]
}

fn masked(output: &FullOutput, secret: &str) {
    assert!(!output.shapes.iter().any(|item| match &item.shape {
        Shape::Text(text) => text.galley.text().contains(secret),
        _ => false,
    }));
}

fn rollback_count(f: &Fixture) -> usize {
    fs::read_dir(f.stage())
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("pre-restore-")
        })
        .count()
}

fn fixture() -> (Fixture, std::path::PathBuf, Vec<u8>) {
    let f = Fixture::new(VALID);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let before = fs::read(f.active()).unwrap();
    let input = backup(
        &f,
        "selected.slbackup",
        &prepare_credential_free_settings(INCOMING).unwrap(),
    );
    (f, input, before)
}

#[test]
fn click_review_then_explicitly_confirm_each_operation_before_fresh_authenticated_open() {
    let (f, input, before) = fixture();
    let source = fs::read(&input).unwrap();
    for (operation, mode, confirm) in [
        (
            RestoreOperation::MergeServers,
            "Merge new servers",
            "Confirm merge",
        ),
        (
            RestoreOperation::Replace,
            "Replace all settings",
            "Confirm replacement",
        ),
    ] {
        let previous = fs::read(f.active()).unwrap();
        let expected_rollbacks = usize::from(operation == RestoreOperation::Replace);
        let ctx = egui::Context::default();
        let mut panel =
            ColdRestorePanel::new(active_for_save(&f, PHRASE), File::open(&input).unwrap());
        click(&ctx, &mut panel, mode);
        masked(&type_factor(&ctx, &mut panel, SOURCE_PHRASE), SOURCE_PHRASE);
        click(&ctx, &mut panel, "Review backup");
        let review = draw(&ctx, &mut panel, true, key(Key::Enter));
        assert!(text_rect(&review, confirm).is_some());
        let other = if operation == RestoreOperation::Replace {
            "Confirm merge"
        } else {
            "Confirm replacement"
        };
        assert!(text_rect(&review, other).is_none());
        assert_eq!(panel.outcome(), None);
        pristine(&f, &previous);
        assert_eq!(rollback_count(&f), expected_rollbacks);
        click(&ctx, &mut panel, confirm);
        let Some(RestoreOutcome::Restored {
            operation: confirmed,
            rollback_name,
        }) = panel.outcome()
        else {
            panic!("exact confirmation did not commit: {:?}", panel.outcome());
        };
        assert_eq!(*confirmed, operation);
        let path = f.stage().join(rollback_name);
        assert_eq!(fs::read(&path).unwrap(), previous);
        let fresh = active_for_save(&f, PHRASE);
        let cfg = fresh.config().unwrap();
        assert_eq!(cfg.servers.len(), 1);
        assert_eq!(cfg.servers[0].key, "new");
        assert_eq!(
            cfg.ssh_hosts.len(),
            usize::from(operation == RestoreOperation::MergeServers)
        );
        assert_eq!(fs::read(&input).unwrap(), source);
        assert_eq!(fs::read(f.legacy()).unwrap(), VALID);
        if operation == RestoreOperation::MergeServers {
            assert_eq!(
                load(&path, PHRASE),
                prepare_credential_free_settings(VALID).unwrap()
            );
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }
}

#[test]
fn wrong_factor_focus_loss_back_and_escape_never_publish() {
    let (f, input, before) = fixture();
    let source = fs::read(&input).unwrap();
    let ctx = egui::Context::default();
    let mut panel = ColdRestorePanel::new(active_for_save(&f, PHRASE), File::open(&input).unwrap());
    click(&ctx, &mut panel, "Replace all settings");
    let now = Instant::now();
    ctx.data_mut(|d| d.insert_temp(clock_id(), now));
    masked(&type_factor(&ctx, &mut panel, WRONG), WRONG);
    click(&ctx, &mut panel, "Review backup");
    let prompt = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&prompt, "Could not unlock this vault.").is_some());
    assert!(text_rect(&prompt, "Backup passphrase").is_some());
    assert!(text_rect(&prompt, "Confirm replacement").is_none());
    pristine(&f, &before);

    let wait = "Wait briefly before trying again.";
    assert!(text_rect(&prompt, wait).is_some());
    ctx.data_mut(|d| d.insert_temp(clock_id(), now + Duration::from_millis(1999)));
    type_factor(&ctx, &mut panel, SOURCE_PHRASE);
    click(&ctx, &mut panel, "Review backup");
    let blocked = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&blocked, wait).is_some());
    assert!(text_rect(&blocked, "Confirm replacement").is_none());
    assert_eq!(rollback_count(&f), 0);
    pristine(&f, &before);
    ctx.data_mut(|d| d.insert_temp(clock_id(), now + Duration::from_secs(2)));
    draw(&ctx, &mut panel, false, vec![]);
    click(&ctx, &mut panel, "Review backup");
    let prompt = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&prompt, "Backup passphrase").is_some());
    assert!(text_rect(&prompt, "Confirm replacement").is_none());

    type_factor(&ctx, &mut panel, SOURCE_PHRASE);
    click(&ctx, &mut panel, "Review backup");
    click(&ctx, &mut panel, "Back to review options");
    let prompt = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&prompt, "Backup passphrase").is_some());
    assert!(text_rect(&prompt, "Confirm replacement").is_none());

    type_factor(&ctx, &mut panel, SOURCE_PHRASE);
    click(&ctx, &mut panel, "Review backup");
    draw(&ctx, &mut panel, true, key(Key::Escape));
    assert_eq!(panel.outcome(), Some(&RestoreOutcome::Cancelled));
    assert_eq!(rollback_count(&f), 0);
    pristine(&f, &before);
    assert_eq!(fs::read(input).unwrap(), source);
    assert!(active_for_save(&f, PHRASE).config().is_some());
}

#[test]
fn reviewed_automatic_source_restores_after_password_change_without_older_factor() {
    let (f, selected, before) = automatic_fixture();
    let source = fs::read(&selected).unwrap();
    let ctx = egui::Context::default();
    let mut panel = ColdRestorePanel::select(active_for_save(&f, NEW_FACTOR));
    let start = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&start, "Review backup").is_none());
    assert!(text_rect(&start, "Backup 1").is_none());
    click(&ctx, &mut panel, "Show automatic backups");
    click(&ctx, &mut panel, "Backup 1");

    let choose = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&choose, "Backup passphrase").is_none());
    assert!(text_rect(&choose, "Confirm merge").is_none());
    click(&ctx, &mut panel, "Review backup");
    assert!(text_rect(&draw(&ctx, &mut panel, true, vec![]), "Confirm merge").is_none());
    click(&ctx, &mut panel, "Merge new servers");
    click(&ctx, &mut panel, "Review backup");

    let reviewed = draw(&ctx, &mut panel, true, key(Key::Enter));
    assert!(text_rect(&reviewed, "Confirm merge").is_some());
    assert!(text_rect(&reviewed, "Confirm replacement").is_none());
    assert_eq!(rollback_count(&f), 0);
    assert_eq!(fs::read(f.active()).unwrap(), before);
    assert_eq!(panel.outcome(), None);

    click(&ctx, &mut panel, "Confirm merge");
    let Some(RestoreOutcome::Restored { operation, rollback_name }) = panel.outcome() else {
        panic!("managed review was not confirmed: {:?}", panel.outcome());
    };
    assert_eq!(*operation, RestoreOperation::MergeServers);
    let rollback = f.stage().join(rollback_name);
    assert_eq!(fs::read(&rollback).unwrap(), before);
    assert_eq!(load(&rollback, NEW_FACTOR), prepare_credential_free_settings(VALID).unwrap());
    assert_eq!(fs::read(&selected).unwrap(), source);
    assert_eq!(fs::read(f.legacy()).unwrap(), INCOMING);
    assert!(!f.stage().join(".settings-save-pending").exists());
    let reopened = active_for_save(&f, NEW_FACTOR);
    let config = reopened.config().unwrap();
    assert_eq!(config.servers[0].key, "new");
    assert_eq!(config.ssh_hosts.len(), 1);
}

#[test]
fn ordinary_export_order_and_autostart_consent_are_checked_before_replace() {
    use crate::app::storage_backup::PortableBackup;
    use launcher_core::vault::profile::ProtectedRestoreSource;

    let f = Fixture::new(VALID);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let before = fs::read(f.active()).unwrap();
    let canonical = prepare_credential_free_settings(br#"{"servers":[{"key":"svc","name":"Svc","command":"not executed","autostart":true}],"ssh_hosts":[]}"#).unwrap();
    // Older portable exports serialize the DTO directly, not in sorted key order.
    let export = serde_json::to_vec(&PortableBackup::from_bytes(&canonical).unwrap()).unwrap();
    assert_ne!(export.as_slice(), canonical.as_slice());
    let input = backup(&f, "manual.slbackup", &export);
    let link = f.profile().join("alias.slbackup");
    std::os::unix::fs::symlink(&input, &link).unwrap();
    assert!(ProtectedRestoreSource::open_selected(&link).is_err());

    let ctx = egui::Context::default();
    let mut panel = ColdRestorePanel::new(
        active_for_save(&f, PHRASE),
        ProtectedRestoreSource::open_selected(&input).unwrap(),
    );
    click(&ctx, &mut panel, "Replace all settings");
    type_factor(&ctx, &mut panel, SOURCE_PHRASE);
    click(&ctx, &mut panel, "Review backup");
    click(&ctx, &mut panel, "Confirm replacement");
    assert_eq!(panel.outcome(), None);
    assert_eq!(rollback_count(&f), 0);
    pristine(&f, &before);
    click(&ctx, &mut panel, "I trust these commands to run after unlock");
    click(&ctx, &mut panel, "Confirm replacement");
    assert!(matches!(panel.outcome(), Some(RestoreOutcome::Restored { .. })));
    assert_eq!(rollback_count(&f), 1);
    assert_eq!(load(&f.active(), PHRASE), canonical);
    assert_eq!(fs::read(f.legacy()).unwrap(), VALID);
}

#[test]
fn merge_full_backup_preserves_existing_records_settings_and_opaque_fields() {
    let current = br#"{
        "servers":[{"key":"keep","name":"Keep","command":"original","opaque":42}],
        "ssh_hosts":[],"theme":"dark","future":{"keep":true},
        "saved_commands":[{"id":"local","name":"Here","command":"untouched"}]
    }"#;
    let incoming = br#"{
        "servers":[{"key":"keep","name":"Conflict","command":"different","autostart":true},
                   {"key":"add","name":"Add","command":"new","opaque":11}],
        "ssh_hosts":[{"id":"other","name":"Elsewhere","host":"offline.invalid"}],
        "theme":"light","app_autostart":true,"future":{"replace":true},
        "scripts":[{"id":"skip","name":"Other","script":"unused","autostart":true}]
    }"#;
    let f = Fixture::new(current);
    f.promote_fixture(PHRASE, PHRASE).unwrap();
    let before = fs::read(f.active()).unwrap();
    let bytes = prepare_credential_free_settings(incoming).unwrap();
    let input = backup(&f, "mixed.slbackup", &bytes);
    let ctx = egui::Context::default();
    let mut panel = ColdRestorePanel::new(active_for_save(&f, PHRASE), File::open(&input).unwrap());
    click(&ctx, &mut panel, "Merge new servers");
    type_factor(&ctx, &mut panel, SOURCE_PHRASE);
    click(&ctx, &mut panel, "Review backup");
    let review = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&review, "Servers to add: 1. Matching keys skipped: 1. Other records skipped: 2.").is_some());
    assert!(text_rect(&review, "I trust these commands to run after unlock").is_none());
    assert_eq!(fs::read(f.active()).unwrap(), before);
    assert_eq!(rollback_count(&f), 0);
    click(&ctx, &mut panel, "Confirm merge");
    let Some(RestoreOutcome::Restored { rollback_name, .. }) = panel.outcome() else {
        panic!("mixed merge failed");
    };
    assert_eq!(fs::read(f.stage().join(rollback_name)).unwrap(), before);
    let mut expected: serde_json::Value = serde_json::from_slice(current).unwrap();
    let source: serde_json::Value = serde_json::from_slice(incoming).unwrap();
    expected["servers"].as_array_mut().unwrap().push(source["servers"][1].clone());
    let expected = prepare_credential_free_settings(&serde_json::to_vec(&expected).unwrap()).unwrap();
    assert_eq!(load(&f.active(), PHRASE), expected);
    assert_eq!(load(&input, SOURCE_PHRASE), bytes);
    assert_eq!(fs::read(f.legacy()).unwrap(), current);
}

#[test]
fn migration_archive_requires_explicit_decoder_and_independent_password() {
    use crate::app::storage_backup::protected_restore::{ProtectedRestoreReview, RestoreFormat};
    let (f, portable, before) = fixture();
    // Use an actual first-protection archive from a separate disposable
    // profile. No synthetic archive encoder or shared unlock key.
    let source = Fixture::new(INCOMING);
    let root = super::super::resolve_fixture_root(source.root.path());
    let (migration, _) = crate::app::storage_backup::review_protection(root).unwrap();
    migration.confirm(SOURCE_PHRASE).unwrap();
    let archive = source.stage().join("before-protection.slarchive");
    let exact = fs::read(&archive).unwrap();
    assert_eq!(load(&archive, SOURCE_PHRASE).as_slice(), INCOMING);
    let future_archive = backup(&f, "future.slarchive",
        br#"{"servers":[],"ssh_hosts":[],"format_version":99}"#);
    let future = prepare_credential_free_settings(
        br#"{"servers":[],"ssh_hosts":[],"schema_version":2}"#,
    ).unwrap();
    let future_backup = backup(&f, "future.slbackup", &future);
    for (path, password, format) in [
        (&archive, SOURCE_PHRASE, RestoreFormat::Portable),
        (&portable, SOURCE_PHRASE, RestoreFormat::MigrationArchive),
        (&archive, PHRASE, RestoreFormat::MigrationArchive),
        (&future_archive, SOURCE_PHRASE, RestoreFormat::MigrationArchive),
        (&future_backup, SOURCE_PHRASE, RestoreFormat::Portable),
    ] {
        let Err((_, error)) = ProtectedRestoreReview::stage_recoverable(
            active_for_save(&f, PHRASE), File::open(path).unwrap(), password,
            RestoreOperation::Replace, format,
        ) else { panic!("unexpected restore admission"); };
        if path == &future_archive || path == &future_backup {
            assert_eq!(error, "This version cannot restore the selected settings format.");
        }
        pristine(&f, &before);
        assert_eq!(rollback_count(&f), 0);
    }
    let ctx = egui::Context::default();
    let mut panel = ColdRestorePanel::from_file(
        active_for_save(&f, PHRASE), File::open(&archive).unwrap(), RestoreFormat::MigrationArchive,
    );
    click(&ctx, &mut panel, "Replace all settings");
    masked(&type_factor(&ctx, &mut panel, SOURCE_PHRASE), SOURCE_PHRASE);
    click(&ctx, &mut panel, "Review backup");
    let review = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&review, "Source: original settings from before vault protection.").is_some());
    pristine(&f, &before);
    click(&ctx, &mut panel, "Confirm replacement");
    let Some(RestoreOutcome::Restored { rollback_name, .. }) = panel.outcome() else {
        panic!("archive restore not confirmed");
    };
    assert_eq!(fs::read(f.stage().join(rollback_name)).unwrap(), before);
    assert_eq!(load(&f.active(), PHRASE), prepare_credential_free_settings(INCOMING).unwrap());
    assert_eq!(fs::read(archive).unwrap(), exact);
    assert_eq!(fs::read(source.legacy()).unwrap(), INCOMING);
    assert_eq!(fs::read(f.legacy()).unwrap(), VALID);
}

#[test]
fn unfocused_restore_cannot_retain_queued_passphrase_input() {
    let (f, input, before) = fixture();
    let ctx = egui::Context::default();
    let mut panel = ColdRestorePanel::new(active_for_save(&f, PHRASE), File::open(&input).unwrap());
    click(&ctx, &mut panel, "Replace all settings");
    for (focused, events) in [
        (false, vec![Event::Text(SOURCE_PHRASE.into())]),
        (
            true,
            vec![
                Event::WindowFocused(false),
                Event::Paste(SOURCE_PHRASE.into()),
                Event::WindowFocused(true),
            ],
        ),
    ] {
        click(&ctx, &mut panel, "Backup passphrase");
        draw(&ctx, &mut panel, focused, events);
        let returned = draw(&ctx, &mut panel, true, vec![]);
        assert!(text_rect(&returned, "Backup passphrase").is_some());
    }
    click(&ctx, &mut panel, "Review backup");
    let output = draw(&ctx, &mut panel, true, vec![]);
    assert!(text_rect(&output, "Confirm replacement").is_none());
    assert_eq!(rollback_count(&f), 0);
    pristine(&f, &before);
}

#[test]
fn unfocused_pointer_release_cannot_confirm_replacement() {
    let (f, input, before) = fixture();
    let ctx = egui::Context::default();
    let mut panel = ColdRestorePanel::new(active_for_save(&f, PHRASE), File::open(&input).unwrap());
    click(&ctx, &mut panel, "Replace all settings");
    type_factor(&ctx, &mut panel, SOURCE_PHRASE);
    click(&ctx, &mut panel, "Review backup");
    let output = draw(&ctx, &mut panel, true, vec![]);
    let pos = text_rect(&output, "Confirm replacement").unwrap().center();
    let event = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for release_on_return in [false, true] {
        draw(
            &ctx,
            &mut panel,
            true,
            vec![Event::PointerMoved(pos), event(true)],
        );
        if release_on_return {
            draw(&ctx, &mut panel, false, vec![]);
        }
        draw(&ctx, &mut panel, release_on_return, vec![event(false)]);
        assert_eq!(panel.outcome(), None);
        assert_eq!(rollback_count(&f), 0);
        pristine(&f, &before);
        draw(&ctx, &mut panel, true, vec![]);
    }
    // A new focused keyboard action can still confirm the same review.
    draw(&ctx, &mut panel, true, key(Key::Tab));
    draw(&ctx, &mut panel, true, key(Key::Enter));
    assert!(matches!(
        panel.outcome(),
        Some(RestoreOutcome::Restored { .. })
    ));
}
