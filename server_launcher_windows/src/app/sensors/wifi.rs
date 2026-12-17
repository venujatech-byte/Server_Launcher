include!("../../../../shared/app/sensors/wifi.rs");

fn platform_permission_notice(ui: &mut Ui, p: &crate::theme::ThemePalette, wifi_snap: &crate::wifi::WifiSnapshot, is_remote: bool) {
    if !is_remote && wifi_snap.details_access_denied {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Windows blocked access-point details. Check Location permissions.")
                .size(11.0).color(p.text_secondary));
            if ui.button("Location settings").clicked() {
                let _ = std::process::Command::new("explorer.exe")
                    .arg("ms-settings:privacy-location").spawn();
            }
        });
    }
}
