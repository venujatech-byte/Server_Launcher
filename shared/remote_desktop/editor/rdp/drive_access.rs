fn confirm_drive_access(path: &std::path::Path, writable: bool) -> bool {
    let access = if writable {
        "The remote PC will be able to read and change files in this folder."
    } else {
        "The remote PC will be able to read files in this folder."
    };
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Share a local folder with the remote PC?")
        .set_description(format!("{}\n\n{}", path.display(), access))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        == rfd::MessageDialogResult::Yes
}
