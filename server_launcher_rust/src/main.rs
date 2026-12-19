#[path = "../../shared/updater.rs"]
mod updater;
#[path = "../../shared/ssh_credentials.rs"]
mod ssh_credentials;
mod app;
pub(crate) use launcher_core::launcher_logs;
#[path = "../../shared/launcher_logs_view.rs"]
mod launcher_logs_view;
#[path = "../../shared/docker/mod.rs"]
#[allow(dead_code)]
mod docker;
#[cfg(target_os = "linux")]
#[path = "../../shared/window_chrome.rs"]
mod window_chrome;
#[path = "../../shared/file_picker.rs"]
mod file_picker;
#[path = "../../shared/config.rs"]
mod config;
mod modals;
mod remote;
pub mod remote_desktop;
mod scanner;
#[path = "../../shared/service/mod.rs"]
mod service;
#[cfg(not(unix))]
mod service_platform;
mod tauri_app;
pub mod adb;
pub mod apps;
pub mod autostart;
pub mod bluetooth;
pub mod commands;
#[path = "../../shared/lucide.rs"]
pub mod lucide;
#[path = "../../shared/power.rs"]
pub mod power;
#[path = "../../shared/procmgr/mod.rs"]
pub mod procmgr;
#[path = "../../shared/script_drain.rs"]
mod script_drain;
pub mod scripts;
pub mod sensors;
#[path = "../../shared/systemd/mod.rs"]
pub mod systemd;
#[path = "../../shared/theme.rs"]
pub mod theme;
pub mod wifi;

#[cfg(not(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions)))]
use app::LauncherApp;
#[cfg(not(target_os = "linux"))]
use app::StartupSettings;
use eframe::egui;

pub fn load_app_icon() -> Option<egui::IconData> {
    let png_bytes = include_bytes!("../assets/icon.png");
    if let Ok(img) = image::load_from_memory(png_bytes) {
        let rgba = img.to_rgba8();
        let (width, height) = (rgba.width(), rgba.height());
        Some(egui::IconData {
            rgba: rgba.into_raw(),
            width,
            height,
        })
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
pub fn ensure_linux_desktop_integration() {
    let home = match std::env::var("HOME") {
        Ok(h) => std::path::PathBuf::from(h),
        Err(_) => return,
    };

    let icon_512_bytes = include_bytes!("../assets/icon.png");
    let icon_96_bytes = include_bytes!("../assets/icon_96.png");

    // 1. Install icons into all standard XDG icon theme and pixmap locations.
    // This ensures GNOME, KDE, XFCE, Cinnamon, and custom themes (such as MacTahoe)
    // find the icon regardless of lookup method or icon size requested.
    let icon_sizes = ["512x512", "256x256", "128x128", "64x64", "48x48", "32x32"];
    for size in icon_sizes {
        let size_dir = home.join(format!(".local/share/icons/hicolor/{}/apps", size));
        if std::fs::create_dir_all(&size_dir).is_ok() {
            let _ = std::fs::write(size_dir.join("server_launcher.png"), icon_512_bytes);
        }
    }

    // 96x96
    let dir_96 = home.join(".local/share/icons/hicolor/96x96/apps");
    if std::fs::create_dir_all(&dir_96).is_ok() {
        let _ = std::fs::write(dir_96.join("server_launcher.png"), icon_96_bytes);
    }

    // Fallbacks: direct ~/.local/share/icons/ and ~/.local/share/pixmaps/
    let base_icon_dir = home.join(".local/share/icons");
    if std::fs::create_dir_all(&base_icon_dir).is_ok() {
        let _ = std::fs::write(base_icon_dir.join("server_launcher.png"), icon_512_bytes);
    }

    let pixmaps_dir = home.join(".local/share/pixmaps");
    if std::fs::create_dir_all(&pixmaps_dir).is_ok() {
        let _ = std::fs::write(pixmaps_dir.join("server_launcher.png"), icon_512_bytes);
    }

    // Primary absolute icon path for guaranteed loading across all desktop environments
    let primary_icon_path = home.join(".local/share/icons/hicolor/512x512/apps/server_launcher.png");

    // Refresh icon cache
    let _ = std::process::Command::new("gtk-update-icon-cache")
        .args(["-f", "-t", &home.join(".local/share/icons/hicolor").to_string_lossy()])
        .output();

    // 2. Determine target binary path.
    // When the user runs the downloaded GitHub release binary from Downloads or a temporary folder,
    // copy it cleanly to ~/.local/bin/server_launcher so the desktop entry and desktop shortcut
    // remain permanently valid even if the user deletes or moves their Downloads folder.
    let current_exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("server_launcher"));
    let local_bin_dir = home.join(".local/bin");
    let target_bin = local_bin_dir.join("server_launcher");

    let is_system_install = current_exe.starts_with("/usr") || current_exe.starts_with("/opt");
    let is_local_bin = current_exe == target_bin;

    let exec_path = if !is_system_install && !is_local_bin {
        let _ = std::fs::create_dir_all(&local_bin_dir);
        if std::fs::copy(&current_exe, &target_bin).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target_bin, std::fs::Permissions::from_mode(0o755));
            }
            target_bin
        } else {
            current_exe.clone()
        }
    } else {
        current_exe.clone()
    };

    // 3. Desktop entry content
    // Specifying the absolute icon path guarantees that GNOME Shell (including custom themes like MacTahoe),
    // KDE, XFCE, and application launchers immediately render the icon.
    let desktop_content = format!(
        "[Desktop Entry]\n\
Version=1.0\n\
Type=Application\n\
Name=Server Launcher\n\
GenericName=Server Launcher & Android Cockpit\n\
Comment=Development Server Launcher, ADB Android Cockpit & System Monitor\n\
Exec=\"{}\" %u\n\
Icon={}\n\
Terminal=false\n\
Categories=Development;Utility;System;\n\
StartupWMClass=server_launcher\n\
StartupNotify=true\n\
Keywords=server;launcher;adb;android;scrcpy;terminal;ssh;docker;monitor;\n\
X-GNOME-UsesNotifications=true\n",
        exec_path.display(),
        primary_icon_path.display()
    );

    // 4. Install desktop entry in ~/.local/share/applications/ (shows in "All Apps")
    let apps_dir = home.join(".local/share/applications");
    if std::fs::create_dir_all(&apps_dir).is_ok() {
        let app_desktop_file = apps_dir.join("server_launcher.desktop");
        let _ = std::fs::write(&app_desktop_file, &desktop_content);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&app_desktop_file, std::fs::Permissions::from_mode(0o755));
        }

        let _ = std::process::Command::new("update-desktop-database")
            .arg(&apps_dir)
            .output();
    }

    // 5. Create Desktop shortcut on ~/Desktop (if Desktop directory exists)
    let desktop_dir = home.join("Desktop");
    if desktop_dir.is_dir() {
        let desktop_file = desktop_dir.join("server_launcher.desktop");
        let _ = std::fs::write(&desktop_file, &desktop_content);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&desktop_file, std::fs::Permissions::from_mode(0o755));
        }

        // On GNOME Shell, desktop entries require gio set metadata::trusted true
        // so the launcher icon activates and can be opened without warning prompts.
        let _ = std::process::Command::new("gio")
            .args(["set", &desktop_file.to_string_lossy(), "metadata::trusted", "true"])
            .output();
    }
}

#[cfg(not(target_os = "linux"))]
pub fn ensure_linux_desktop_integration() {}

/// eframe keeps its event loop from the unlock window. Select XWayland
/// before the first launcher window so the main surface can really hide.
#[cfg(target_os = "linux")]
pub(crate) fn launcher_event_loop_builder() -> Option<eframe::EventLoopBuilderHook> {
    let available = std::env::var_os("DISPLAY").is_some() && x11_dl::xlib::Xlib::open().is_ok_and(|xlib| unsafe {
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() { return false; }
        (xlib.XCloseDisplay)(display);
        true
    });
    available.then(|| Box::new(|builder: &mut winit::event_loop::EventLoopBuilder<_>| {
        use winit::platform::x11::EventLoopBuilderExtX11;
        builder.with_x11();
    }) as eframe::EventLoopBuilderHook)
}

#[cfg(target_os = "linux")]
fn run_owned_protected_viewer() -> eframe::Result<()> {
    if std::env::var_os("SERVER_LAUNCHER_ASKPASS_HOST").is_some() {
        return Err(eframe::Error::AppCreation("Protected viewer admission refused.".into()));
    }
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let (host, settings, theme, protocol, authority) = remote_desktop::session::protected_direct::admit_child(&arguments)
        .map_err(|error| eframe::Error::AppCreation(Box::new(error)))?;
    remote_desktop::prepare_viewer_display_backend();
    remote_desktop::viewer::run_protected_direct(host, settings, &theme, protocol, authority)
}

#[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    // There is no fallback to ordinary main in this explicitly different
    // debug binary, including askpass, remote viewer and ADB child requests.
    app::protected_startup_lab::run()
}

#[cfg(not(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions)))]
#[cfg_attr(windows, windows_subsystem = "windows")]
fn main() -> eframe::Result<()> {
    #[cfg(target_os = "linux")]
    let dumps_disabled = launcher_core::disable_process_dumps()
        .inspect_err(|error| eprintln!("Could not disable Linux process dumps: {error}"))
        .is_ok();
    #[cfg(target_os = "linux")]
    let from_setup = {
        let mut args = std::env::args_os().skip(1);
        if args.next().as_deref().is_some_and(|arg| arg == app::first_protection::MODE) {
            if !app::first_protection::run(args, dumps_disabled)? {
                return Ok(());
            }
            true
        } else {
            if args.any(|arg| arg == app::first_protection::MODE) {
                return Err(eframe::Error::AppCreation("Invalid protected setup arguments.".into()));
            }
            false
        }
    };
    #[cfg(target_os = "linux")]
    if std::env::var_os(remote_desktop::session::protected_direct::AUTH_FD).is_some() {
        if !dumps_disabled {
            return Err(eframe::Error::AppCreation("Protected viewer admission refused.".into()));
        }
        return run_owned_protected_viewer();
    }
    // Classify before any helper or settings reader. Ambiguous storage
    // can only open the blocked window, never an ambient credential helper.
    #[cfg(target_os = "linux")]
    let probe = if from_setup {
        // A successful setup can only continue to ordinary authenticated
        // unlock, never legacy if its protected name changed or disappeared.
        Err(std::io::Error::other("Continue to the protected password gate."))
    } else {
        launcher_core::vault::profile::LegacyAccess::reserve(&config::ConfigFile::default_path())
    };
    if std::env::var_os("SERVER_LAUNCHER_ASKPASS_HOST").is_some() {
        #[cfg(target_os = "linux")]
        if probe.is_err() {
            std::process::exit(1);
        }
        if let Err(error) = ssh_credentials::write_ssh_askpass_secret(None) {
            eprintln!("Server Launcher SSH askpass failed: {error}");
            std::process::exit(1);
        }
        std::process::exit(0);
    }
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--winget-job") {
        apps::winget_job::run();
    }
    let mut session_args = std::env::args_os().skip(1);
    let session_mode = session_args.next();
    let inherited = session_mode.as_deref().is_some_and(|arg| arg == "--remote-session-stdin");
    if inherited || session_mode.as_deref().is_some_and(|arg| arg == "--remote-session") {
        #[cfg(target_os = "linux")]
        if probe.is_err() {
            return Err(eframe::Error::AppCreation("Ambient desktop settings are unavailable.".into()));
        }
        use remote_desktop::credentials::DesktopProtocol;
        let host = session_args.next().and_then(|arg| arg.into_string().ok());
        let protocol = match session_args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
            Some("RDP") => Some(DesktopProtocol::Rdp),
            Some("VNC") => Some(DesktopProtocol::Vnc),
            _ => None,
        };
        let path = session_args.next().map(std::path::PathBuf::from);
        let theme = session_args.next().and_then(|arg| arg.into_string().ok());
        if let (Some(host), Some(protocol), Some(path), Some(theme)) = (host, protocol, path, theme) {
            let test_pattern = session_args.next().is_some_and(|arg| arg == "--test-pattern");
            #[cfg(target_os = "linux")]
            remote_desktop::prepare_viewer_display_backend();
            return remote_desktop::viewer::run(&host, protocol, &path, &theme, test_pattern, inherited);
        }
        eprintln!("Invalid remote desktop session arguments.");
        return Ok(());
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(index) = args.iter().position(|arg| arg == "--adb-cockpit" || arg.starts_with("--adb-cockpit=")) {
        if let Some(serial) = args[index].strip_prefix("--adb-cockpit=") {
            std::env::set_var("SERVER_LAUNCHER_ADB_SERIAL", serial);
        } else if let Some(serial) = args.get(index + 1) {
            std::env::set_var("SERVER_LAUNCHER_ADB_SERIAL", serial);
        }
        // A protected cockpit can receive a parent palette, not permission
        // to reopen legacy settings or launch the standalone profile reader.
        #[cfg(target_os = "linux")]
        if probe.is_err() && std::env::var_os("SERVER_LAUNCHER_ADB_THEME").is_none() {
            return Err(eframe::Error::AppCreation("Open the cockpit from the unlocked launcher.".into()));
        }
        tauri_app::run();
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    let Some(app::protected_entry::Admission { settings, lease: legacy_access }) =
        app::protected_entry::desktop(probe, dumps_disabled)? else { return Ok(()) };
    #[cfg(target_os = "linux")]
    launcher_core::runtime_work::track_desktop_session();
    #[cfg(target_os = "linux")]
    let handoff = app::first_protection::Handoff::default();
    #[cfg(target_os = "linux")]
    let setup = handoff.clone();
    #[cfg(target_os = "linux")]
    let can_restart_for_setup = dumps_disabled && std::env::var_os("WAYLAND_SOCKET").is_none();
    #[cfg(target_os = "linux")]
    ensure_linux_desktop_integration();

    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("server_launcher")
        .with_title("Server Launcher (Rust)")
        .with_inner_size([1200.0, 780.0])
        .with_min_inner_size([800.0, 500.0])
        .with_transparent(cfg!(target_os = "linux"))
        // Custom titlebar: native decorations on eframe are the legacy server-side
        // style, so we draw our own modern GTK4/Adwaita-style headerbar instead.
        .with_decorations(false);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        #[cfg(target_os = "linux")]
        event_loop_builder: launcher_event_loop_builder(),
        // A Wayland frame callback for either viewport can stall the shared UI event loop.
        #[cfg(target_os = "linux")]
        vsync: std::env::var_os("WAYLAND_DISPLAY").is_none(),
        ..Default::default()
    };

    eframe::run_native(
        "Server Launcher",
        native_options,
        Box::new(move |cc| {
            #[cfg(not(target_os = "linux"))]
            let settings = StartupSettings::open_legacy();
            let initial_theme = settings.theme();
            initial_theme.palette().apply_to_context(&cc.egui_ctx);

            // Initialize Lucide icon pack font for crisp, reliable vector icon rendering
            lucide::setup_lucide_font(&cc.egui_ctx);

            // Scale UI for comfortable modern HiDPI reading
            cc.egui_ctx.set_pixels_per_point(1.15);

            let mut style = (*cc.egui_ctx.style()).clone();
            style.text_styles = [
                (egui::TextStyle::Heading, egui::FontId::new(20.0, egui::FontFamily::Proportional)),
                (egui::TextStyle::Name("Subheading".into()), egui::FontId::new(16.0, egui::FontFamily::Proportional)),
                (egui::TextStyle::Body, egui::FontId::new(14.0, egui::FontFamily::Proportional)),
                (egui::TextStyle::Button, egui::FontId::new(13.5, egui::FontFamily::Proportional)),
                (egui::TextStyle::Monospace, egui::FontId::new(13.0, egui::FontFamily::Monospace)),
                (egui::TextStyle::Small, egui::FontId::new(11.5, egui::FontFamily::Proportional)),
            ].into();
            style.spacing.item_spacing = egui::vec2(8.0, 7.0);
            style.spacing.button_padding = egui::vec2(9.0, 5.0);
            cc.egui_ctx.set_style(style);

            let app = LauncherApp::new(cc, settings);
            #[cfg(target_os = "linux")]
            let app = {
                let mut app = app;
                app.enable_first_protection(setup, can_restart_for_setup);
                app
            };
            Ok(Box::new(app))
        }),
    )?;
    launcher_logs::flush();
    #[cfg(target_os = "linux")]
    {
        drop(legacy_access);
        // If a setup receipt exists this replaces the retired process,
        // before the ordinary update installer path can run.
        handoff.restart_if_ready()?;
    }
    updater::install_pending();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_app_icon() {
        let icon = load_app_icon();
        assert!(icon.is_some(), "Icon failed to load from memory!");
        let icon = icon.unwrap();
        println!("Loaded icon: {}x{}, bytes: {}", icon.width, icon.height, icon.rgba.len());
        assert_eq!(icon.width, 512);
        assert_eq!(icon.height, 512);
    }

    #[test]
    fn test_color_image_creation() {
        let png_bytes = include_bytes!("../assets/icon.png");
        let img = image::load_from_memory(png_bytes).expect("image load failed");
        let rgba = img.to_rgba8();
        let (w, h) = (rgba.width() as usize, rgba.height() as usize);
        let color_image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba.into_raw());
        assert_eq!(color_image.size, [512, 512]);
        assert_eq!(color_image.pixels.len(), 512 * 512);
    }
}
