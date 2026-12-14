use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(crate) type SaveResult =
    Result<(PathBuf, Option<Result<arboard::Clipboard, arboard::Error>>), String>;

pub(crate) fn save_with_clipboard(
    frame: egui::ColorImage,
    host: &str,
    protocol: &str,
    copy: bool,
    folder: Option<PathBuf>,
) -> SaveResult {
    let clipboard = copy.then(|| copy_frame(&frame));
    save(frame, host, protocol, folder).map(|path| (path, clipboard))
}

fn copy_frame(frame: &egui::ColorImage) -> Result<arboard::Clipboard, arboard::Error> {
    let mut clipboard = arboard::Clipboard::new()?;
    clipboard.set_image(arboard::ImageData {
        width: frame.size[0],
        height: frame.size[1],
        bytes: frame
            .pixels
            .iter()
            .flat_map(|pixel| pixel.to_array())
            .collect::<Vec<_>>()
            .into(),
    })?;
    Ok(clipboard)
}

pub(crate) fn save(
    frame: egui::ColorImage,
    host: &str,
    protocol: &str,
    folder: Option<PathBuf>,
) -> Result<PathBuf, String> {
    let folder = match folder {
        Some(folder) => folder,
        None => pictures()?.join("ServerLauncher"),
    };
    let time = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let stem = format!(
        "{}_{}_{time}",
        safe_host(host),
        protocol.to_ascii_lowercase()
    );
    save_in(&frame, &folder, &stem).map_err(|error| format!("Could not save screenshot: {error}"))
}

include!("../../../shared/remote_desktop/screenshot.rs");
