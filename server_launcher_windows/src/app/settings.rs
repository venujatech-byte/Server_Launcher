const WINDOWS_EDITION: bool = true;
// The Windows edition also builds as a diagnostic binary on Linux, but
// has no protected desktop entry point or Windows process/ACL receipts.
#[cfg(target_os = "linux")]
impl LauncherApp {
    fn first_protection_controls(&mut self, _ui: &mut Ui) {}

    fn cold_close_controls(&mut self, ui: &mut Ui) {
        ui.label("Protected sessions are unavailable in this edition.");
    }
}

include!("../../../shared/ui_kit/settings.rs");
