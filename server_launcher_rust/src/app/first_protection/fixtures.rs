//! Disposable first-use acceptance; never admitted by ordinary startup.
use super::*;
use crate::app::cold_close::input_fixture::{click, fill};

fn print_ui(
    window: &mut SetupWindow,
    context: &Context,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(560.0, 430.0),
        )),
        focused: true,
        events,
        ..Default::default()
    };
    context.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| window.show(ui));
    })
}

pub(in crate::app) fn confirm_ui(
    legacy: &Path,
    home: &Path,
    review: ReviewedMigration,
    preview: BackupPreview,
    trust: MigrationTrust,
    factor: &str,
) -> io::Result<()> {
    let flow = Review::new(review, preview, trust, LocalDependencies::new(home));
    let mut window = SetupWindow {
        phase: Phase::Review(Box::new(flow)),
        accepted: Rc::new(Cell::new(false)),
        retry_stamp: None,
    };
    let ctx = Context::default();
    {
        let mut frame = |events| print_ui(&mut window, &ctx, events);
        click(&mut frame, "Continue to password");
        fill(&mut frame, "New password (at least 12 characters)", factor);
        fill(
            &mut frame,
            "Repeat new password",
            "not the fixture password",
        );
        click(&mut frame, "Confirm encryption"); // Disabled until both match.
    }
    assert!(matches!(&window.phase, Phase::Review(_)));
    assert!(!legacy.with_file_name(".launcher-vault").exists());
    print_ui(
        &mut window,
        &ctx,
        vec![
            egui::Event::WindowFocused(false),
            egui::Event::Paste(factor.into()),
            egui::Event::WindowFocused(true),
        ],
    );
    assert!(matches!(&window.phase, Phase::Review(form) if form.password.is_none()));

    {
        let mut frame = |events| print_ui(&mut window, &ctx, events);
        click(&mut frame, "Continue to password");
        fill(&mut frame, "New password (at least 12 characters)", factor);
        fill(&mut frame, "Repeat new password", factor);
        click(&mut frame, "Confirm encryption");
    }
    let deadline = Instant::now() + Duration::from_secs(120);
    while matches!(&window.phase, Phase::Saving(_)) && Instant::now() < deadline {
        print_ui(&mut window, &ctx, vec![]);
        thread::sleep(Duration::from_millis(30));
    }
    if let Phase::Refused(reason) = &window.phase {
        return Err(io::Error::other(reason.clone()));
    }
    assert!(matches!(&window.phase, Phase::Completed));
    assert!(
        !window.accepted.get(),
        "save must not sign in or skip the next consent"
    );
    click(
        |events| print_ui(&mut window, &ctx, events),
        "Continue to unlock",
    );
    assert!(window.accepted.get());
    println!("First-use Security controls: masked two entries, refused a mismatch, cleared on focus loss, confirmed encryption, and required a separate fresh unlock.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FD: &str = "SL_FIRST_PROTECTION_FIXTURE_FD";
    const CHILD: &str = "app::first_protection::fixtures::tests::child_setup_ticket";

    #[test]
    fn setup_handoff_requires_certified_exit_and_is_single_use_in_a_child() {
        let stamp = [0x6a; STAMP_SIZE];
        let handoff = Handoff::default();
        let mut controls = Controls {
            handoff: Some(handoff.clone()),
            pending: Some(stamp),
            ..Controls::default()
        };
        assert!(handoff.0.take().is_none());
        controls.certify_exit();
        assert_eq!(handoff.0.take(), Some(stamp));
        controls.certify_exit();
        assert!(handoff.0.take().is_none());

        let own_file = ticket_file(&stamp).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap());
        let fd = transfer_ticket(&mut child, own_file.try_clone().unwrap()).unwrap();
        child
            .args(["--ignored", "--exact", CHILD])
            .env(FD, fd.to_string());
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        assert!(
            read_stamp(own_file).is_err(),
            "the already consumed offset must be refused"
        );
    }

    #[test]
    #[ignore = "subprocess consumes a private synthetic setup receipt"]
    fn child_setup_ticket() {
        let raw = std::env::var_os(FD).expect("missing fixture descriptor");
        assert_eq!(
            read_ticket(std::iter::once(raw.clone())).unwrap(),
            [0x6a; STAMP_SIZE]
        );
        assert!(read_ticket(std::iter::once(raw)).is_err());
    }

    #[test]
    fn setup_handoff_refuses_missing_extra_and_named_file_tickets() {
        assert!(read_ticket(std::iter::empty()).is_err());
        assert!(
            read_ticket([OsString::from("7"), OsString::from("--adb-cockpit")].into_iter())
                .is_err()
        );
        assert!(read_ticket([OsString::from("1")].into_iter()).is_err());
        let mut named = tempfile::NamedTempFile::new().unwrap();
        named.as_file_mut().write_all(&[0x24; STAMP_SIZE]).unwrap();
        named.as_file_mut().seek(SeekFrom::Start(0)).unwrap();
        assert!(read_stamp(named.reopen().unwrap()).is_err());
        let short = ticket_file(&[0x42; STAMP_SIZE]).unwrap();
        short.set_len(3).unwrap();
        assert!(read_stamp(short).is_err());
    }
}
