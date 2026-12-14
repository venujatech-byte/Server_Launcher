#[derive(serde::Serialize)]
struct AdbThemeInfo {
    theme: String,
    is_dark: bool,
    bg: String,
    side: String,
    surface: String,
    surface2: String,
    well: String,
    line: String,
    text: String,
    muted: String,
    dim: String,
    accent: String,
    accent_strong: String,
    accent_soft: String,
    accent_text: String,
}

#[tauri::command]
fn adb_theme_info() -> AdbThemeInfo {
    use crate::theme::{current_gtk4_accent_color, parse_hex_color, ThemeMode};

    // A launched cockpit has a snapshot of the parent palette, not the vault key.
    let (theme_mode, mut palette) = match std::env::var("SERVER_LAUNCHER_ADB_THEME") {
        Ok(theme) => {
            let mode = ThemeMode::from_id_str(&theme);
            (mode, mode.palette())
        }
        Err(_) => {
            // Keep the legacy standalone --adb-cockpit presentation preference.
            let config = crate::config::ConfigFile::load_from_file(&crate::config::ConfigFile::default_path());
            let mode = config.theme.as_deref().map(ThemeMode::from_id_str).unwrap_or(ThemeMode::NocturnalCommand);
            let mut palette = mode.palette();
            match config.accent_color.as_deref() {
                None | Some("system" | "gtk4") => palette.apply_accent(current_gtk4_accent_color()),
                Some(color) => {
                    if let Some(color) = parse_hex_color(color) {
                        palette.apply_accent(color);
                    }
                }
            }
            (mode, palette)
        }
    };
    if let Ok(env_acc) = std::env::var("SERVER_LAUNCHER_ADB_ACCENT") {
        if let Some(c) = parse_hex_color(&env_acc) {
            palette.apply_accent(c);
        }
    }
    if let Ok(env_bg) = std::env::var("SERVER_LAUNCHER_ADB_BG") {
        if let Some(c) = parse_hex_color(&env_bg) {
            palette.bg_app = c;
            palette.bg_main = c;
        }
    }
    if let Ok(env_sb) = std::env::var("SERVER_LAUNCHER_ADB_SIDEBAR") {
        if let Some(c) = parse_hex_color(&env_sb) {
            palette.bg_sidebar = c;
        }
    }
    if let Ok(env_card) = std::env::var("SERVER_LAUNCHER_ADB_CARD") {
        if let Some(c) = parse_hex_color(&env_card) {
            palette.bg_card = c;
        }
    }
    if let Ok(env_btn) = std::env::var("SERVER_LAUNCHER_ADB_BUTTON") {
        if let Some(c) = parse_hex_color(&env_btn) {
            palette.bg_button = c;
        }
    }
    if let Ok(env_well) = std::env::var("SERVER_LAUNCHER_ADB_WELL") {
        if let Some(c) = parse_hex_color(&env_well) {
            palette.bg_subtle = c;
        }
    }
    if let Ok(env_at) = std::env::var("SERVER_LAUNCHER_ADB_ACCENT_TEXT") {
        if let Some(c) = parse_hex_color(&env_at) {
            palette.accent_text = c;
        }
    }

    let hex = |c: egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let rgba = |c: egui::Color32, a: f32| format!("rgba({}, {}, {}, {:.2})", c.r(), c.g(), c.b(), a);

    AdbThemeInfo {
        theme: theme_mode.id_str().to_string(),
        is_dark: palette.is_dark,
        bg: hex(palette.bg_app),
        side: hex(palette.bg_sidebar),
        surface: hex(palette.bg_card),
        surface2: hex(palette.bg_button),
        well: hex(palette.bg_subtle),
        line: "transparent".into(),
        text: hex(palette.text_primary),
        muted: hex(palette.text_secondary),
        dim: hex(palette.text_muted),
        accent: hex(palette.accent),
        accent_strong: hex(palette.accent_hover),
        accent_soft: rgba(palette.accent, 0.16),
        accent_text: hex(palette.accent_text),
    }
}

#[tauri::command]
fn adb_accent_color() -> Option<String> {
    std::env::var("SERVER_LAUNCHER_ADB_ACCENT").ok()
}
