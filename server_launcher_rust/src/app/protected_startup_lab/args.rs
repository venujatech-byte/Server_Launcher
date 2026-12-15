use std::ffi::OsString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Startup,
    Restore,
    RestoreAutomatic,
    Lock,
}

pub(super) fn mode(mut args: impl Iterator<Item = OsString>, askpass: bool) -> Option<Mode> {
    let flag = args.next()?;
    if askpass || args.next().is_some() {
        return None;
    }
    match flag.to_str()? {
        "--protected-startup-lab" => Some(Mode::Startup),
        "--protected-startup-restore-lab" => Some(Mode::Restore),
        "--protected-startup-restore-automatic-lab" => Some(Mode::RestoreAutomatic),
        "--protected-app-lock-lab" => Some(Mode::Lock),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn only_each_exact_lab_sole_flag_can_start_a_fixture() {
    let mode = |args: &[&str], askpass| mode(args.iter().map(OsString::from), askpass);
    assert_eq!(
        mode(&["--protected-startup-lab"], false),
        Some(Mode::Startup)
    );
    assert_eq!(
        mode(&["--protected-startup-restore-lab"], false),
        Some(Mode::Restore)
    );
    assert_eq!(
        mode(&["--protected-startup-restore-automatic-lab"], false),
        Some(Mode::RestoreAutomatic)
    );
    assert_eq!(mode(&["--protected-app-lock-lab"], false), Some(Mode::Lock));
    for flag in [
        "--protected-startup-lab",
        "--protected-startup-restore-lab",
        "--protected-startup-restore-automatic-lab",
        "--protected-app-lock-lab",
    ] {
        assert_eq!(mode(&[flag], true), None);
        for extra in [
            flag,
            "profile",
            "--rdp-viewer",
            "--vnc-viewer",
            "--adb-cockpit",
        ] {
            assert_eq!(mode(&[flag, extra], false), None);
            assert_eq!(mode(&[extra, flag], false), None);
        }
    }
    for input in [
        "--rdp-viewer",
        "--vnc-viewer",
        "--adb-cockpit",
        "settings.slvault",
    ] {
        assert_eq!(mode(&[input], false), None);
    }
    assert_eq!(mode(&[], false), None);
}
