use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[cfg(windows)]
pub(super) type ClipboardOwner = ();
#[cfg(not(windows))]
pub(super) type ClipboardOwner = arboard::Clipboard;

pub(crate) type SaveResult =
    Result<(PathBuf, Option<Result<ClipboardOwner, String>>), String>;

pub(crate) fn save_with_clipboard(
    frame: egui::ColorImage,
    host: &str,
    protocol: &str,
    copy: bool,
    folder: Option<PathBuf>,
) -> SaveResult {
    let path = save(&frame, host, protocol, folder)?;
    let clipboard = copy.then(|| copy_frame(&frame, &path));
    Ok((path, clipboard))
}

fn copy_frame(frame: &egui::ColorImage, _path: &Path) -> Result<ClipboardOwner, String> {
    let bytes = frame.pixels.iter().flat_map(|pixel| pixel.to_array()).collect::<Vec<_>>();
    #[cfg(windows)]
    {
        let image = super::clipboard_image::ClipboardImage {
            width: frame.size[0],
            height: frame.size[1],
            rgba: bytes,
        };
        super::clipboard_sync::write_windows_image(&image, Some(_path))
    }
    #[cfg(not(windows))]
    {
        let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
        clipboard.set_image(arboard::ImageData {
            width: frame.size[0],
            height: frame.size[1],
            bytes: bytes.into(),
        }).map_err(|error| error.to_string())?;
        Ok(clipboard)
    }
}
fn save(
    frame: &egui::ColorImage,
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
    save_in(frame, &folder, &stem).map_err(|error| format!("Could not save screenshot: {error}"))
}

include!("../../../shared/remote_desktop/screenshot.rs");
