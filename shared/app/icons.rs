use eframe::egui;
use std::sync::{Arc, OnceLock};

fn decode(bytes: &[u8]) -> Option<egui::IconData> {
    let image = image::load_from_memory(bytes).ok()?.into_rgba8();
    Some(egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

pub(crate) fn window_icon() -> Option<Arc<egui::IconData>> {
    static ICON: OnceLock<Option<Arc<egui::IconData>>> = OnceLock::new();
    ICON.get_or_init(|| decode(include_bytes!("../../assets/icon.png")).map(Arc::new)).clone()
}

pub(crate) fn viewport() -> egui::ViewportBuilder {
    let viewport = egui::ViewportBuilder::default();
    match window_icon() {
        Some(icon) => viewport.with_icon(icon),
        None => viewport,
    }
}

pub(crate) fn tray_icon() -> Option<egui::IconData> {
    #[cfg(windows)]
    let bytes = include_bytes!("../../assets/server-launcher-icons/windows/tray/tray_32.png");
    #[cfg(not(windows))]
    let bytes = include_bytes!("../../assets/server-launcher-icons/linux/tray/tray_48.png");
    decode(bytes)
}

#[cfg(target_os = "linux")]
pub(crate) fn install_linux_icons(home: &std::path::Path) {
    let base = home.join(".local/share/icons");
    let install = |dir: std::path::PathBuf, bytes: &[u8]| {
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(dir.join("server_launcher.png"), bytes);
        }
    };
    macro_rules! install_sizes {
        ($($size:literal),*) => {
            $(install(base.join(concat!("hicolor/", $size, "/apps")),
                include_bytes!(concat!("../../assets/server-launcher-icons/linux/hicolor/", $size, "/apps/server-launcher.png")));)*
        };
    }
    install_sizes!("16x16", "22x22", "24x24", "32x32", "48x48", "64x64", "96x96", "128x128", "256x256", "512x512");
    let fallback = include_bytes!("../../assets/icon.png");
    install(base, fallback);
    install(home.join(".local/share/pixmaps"), fallback);
}

#[test]
fn tray_uses_small_artwork() {
    let image = tray_icon().unwrap();
    let side = if cfg!(windows) { 32 } else { 48 };
    assert_eq!((image.width, image.height), (side, side));
}
