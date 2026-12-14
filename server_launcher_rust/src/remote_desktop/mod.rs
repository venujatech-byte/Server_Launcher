#[cfg(debug_assertions)]
#[path = "../../../shared/remote_desktop/stats.rs"]
mod stats;
#[cfg(all(windows, debug_assertions))]
#[path = "../../../shared/remote_desktop/key_trace.rs"]
mod key_trace;
#[path = "../../../shared/remote_desktop/clipboard_image.rs"]
pub(crate) mod clipboard_image;
pub(crate) mod clipboard_sync;
#[path = "../../../shared/remote_desktop/credentials.rs"]
pub mod credentials;
#[path = "../../../shared/remote_desktop/editor.rs"]
pub(crate) mod editor;
#[path = "../../../shared/remote_desktop/framebuffer.rs"]
pub(crate) mod framebuffer;
#[path = "../../../shared/remote_desktop/input.rs"]
pub(crate) mod input;
#[path = "../../../shared/remote_desktop/keymap.rs"]
pub(crate) mod keymap;
mod os_logo;
pub(crate) mod probe;
#[path = "../../../shared/remote_desktop/profile.rs"]
pub(crate) mod profile;
#[path = "../../../shared/remote_desktop/rdp.rs"]
pub(crate) mod rdp;
#[path = "../../../shared/remote_desktop/rdp_drives.rs"]
pub(crate) mod rdp_drives;
#[path = "../../../shared/remote_desktop/rdp_clipboard.rs"]
pub(crate) mod rdp_clipboard;
#[path = "../../../shared/remote_desktop/setup/mod.rs"]
pub(crate) mod setup;
#[path = "../../../shared/remote_desktop/rdp_input.rs"]
pub(crate) mod rdp_input;
#[path = "../../../shared/remote_desktop/recording.rs"]
mod recording;
pub(crate) mod screenshot;
#[path = "../../../shared/remote_desktop/session.rs"]
pub(crate) mod session;
#[path = "../../../shared/remote_desktop/trust.rs"]
pub(crate) mod trust;
#[path = "../../../shared/remote_desktop/tunnel.rs"]
pub(crate) mod tunnel;
#[path = "../../../shared/remote_desktop/ui_kit.rs"]
pub(crate) mod ui_kit;
pub(crate) mod viewer;
#[path = "../../../shared/remote_desktop/vnc.rs"]
pub(crate) mod vnc;
#[path = "../../../shared/remote_desktop/ssh_audio.rs"]
mod ssh_audio;
mod vnc_clipboard;
#[cfg(target_os = "linux")]
#[path = "../../../shared/remote_desktop/x11_keyboard.rs"]
mod x11_keyboard;
#[cfg(target_os = "windows")]
#[path = "../../../shared/remote_desktop/windows_keyboard.rs"]
mod windows_keyboard;

#[cfg(target_os = "linux")]
pub(crate) fn prepare_viewer_display_backend() {
    x11_keyboard::prefer_x11_when_available();
}
