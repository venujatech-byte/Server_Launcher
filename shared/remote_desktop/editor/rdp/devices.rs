pub(crate) fn rdp_devices(
    ui: &mut Ui,
    draft: &mut Option<RdpProfile>,
    palette: &ThemePalette,
) {
    let mut profile = draft.clone().unwrap_or_default();
    ui.add_enabled_ui(profile.enabled, |ui| {
        kit::section(ui, palette, "Drive redirection", |ui| {
            ui.add_space(4.0);
            kit::status_line(ui, palette, "Shared folders are visible to the remote PC for this session.");
            if kit::compact_button(ui, "Add folder…", palette).clicked() {
                if let Some(path) = crate::file_picker::FileDialog::new().pick_folder() {
                    if confirm_drive_access(&path, false) {
                        profile.drives.push(DriveShare {
                            path,
                            writable: false,
                        });
                    }
                }
            }
            if profile.drives.is_empty() {
                kit::status_line(ui, palette, "No folders configured.");
            }
            let mut remove = None;
            for (index, drive) in profile.drives.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(drive.path.display().to_string());
                    let mut writable = drive.writable;
                    if kit::switch(
                        ui,
                        &mut writable,
                        "Allow remote changes",
                        None,
                        palette,
                    )
                    .changed()
                    {
                        drive.writable = if writable {
                            confirm_drive_access(&drive.path, true)
                        } else {
                            false
                        };
                    }
                    if kit::compact_button(ui, "Remove", palette).clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                profile.drives.remove(index);
            }
        });

        ui.add_space(10.0);
        kit::section(ui, palette, "Experience", |ui| {
            ui.add_space(4.0);
            kit::two_fields(
                ui,
                |ui| kit::switch(ui, &mut profile.wallpaper, "Wallpaper", None, palette),
                |ui| {
                    kit::switch(ui, &mut profile.font_smoothing, "Font smoothing", None, palette)
                },
            );
            ui.add_space(10.0);
            kit::two_fields(
                ui,
                |ui| kit::switch(ui, &mut profile.animations, "Animations", None, palette),
                |ui| kit::switch(ui, &mut profile.themes, "Themes", None, palette),
            );
        });

        ui.add_space(12.0);
        kit::switch(
            ui,
            &mut profile.admin_session,
            "Administrative session",
            Some("Requests the server's administrative session; server policy and permissions apply."),
            palette,
        );
    });
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
}
