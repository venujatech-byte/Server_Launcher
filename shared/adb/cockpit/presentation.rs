include!("palette.rs");

// The guarded route is an isolated fixture until protected startup selects
// that policy explicitly. It is never the ordinary Tauri theme loader.
#[cfg(all(test, target_os = "linux"))]
include!("palette_guard.rs");

#[tauri::command]
fn adb_theme_info() -> AdbThemeInfo {
    use crate::config::ConfigFile;

    cockpit_theme_info(
        |name| std::env::var(name).ok(),
        || Some(ConfigFile::load_from_file(&ConfigFile::default_path())),
        crate::theme::current_gtk4_accent_color,
    )
}

#[tauri::command]
fn adb_accent_color() -> Option<String> {
    std::env::var("SERVER_LAUNCHER_ADB_ACCENT").ok()
}
