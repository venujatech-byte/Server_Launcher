pub(crate) fn vnc_notes(ui: &mut Ui, palette: &ThemePalette) {
    kit::status_line(
        ui,
        palette,
        "Classic VNC clipboard supports Latin-1 text only. Click the remote desktop before pasting.",
    );
    ui.add_space(6.0);
    kit::status_line(
        ui,
        palette,
        "Server bell messages are ignored. Dynamic resolution depends on server support.",
    );
}
