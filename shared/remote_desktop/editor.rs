use super::profile::*;
use super::ui_kit as kit;
use crate::theme::ThemePalette;
use egui::{Response, RichText, Ui};

pub(crate) fn new_rdp_profile(defaults: &crate::config::RemoteDesktopSettings) -> RdpProfile {
    RdpProfile {
        quality: defaults.default_quality,
        clipboard: defaults.default_clipboard,
        scaling: defaults.default_scaling,
        auto_reconnect: defaults.default_auto_reconnect,
        ..RdpProfile::default()
    }
}

fn new_vnc_profile(host: &str, defaults: &crate::config::RemoteDesktopSettings) -> VncProfile {
    VncProfile {
        quality: defaults.default_quality,
        clipboard: defaults.default_clipboard,
        scaling: defaults.default_scaling,
        auto_reconnect: defaults.default_auto_reconnect,
        tunnel_via_ssh: super::vnc::needs_unencrypted_warning(host),
        ..VncProfile::default()
    }
}

/// An optional display host must match the General tab. The profile stores only the port.
pub(crate) fn vnc_port(value: &str, host: &str) -> Option<u16> {
    let value = value.trim();
    if let Ok(port) = value.parse::<u16>() {
        return (port != 0).then_some(port);
    }
    let (prefix, display) = value.rsplit_once(':')?;
    let unbracket = |s: &str| s.trim_matches(['[', ']']).to_ascii_lowercase();
    if !prefix.is_empty() && unbracket(prefix) != unbracket(host.trim()) {
        return None;
    }
    if prefix.contains(':') && !(prefix.starts_with('[') && prefix.ends_with(']')) {
        return None;
    }
    5900u16.checked_add(display.parse().ok()?)
}

fn clipboard_items() -> &'static [(Clipboard, &'static str)] {
    &[
        (Clipboard::Both, "Both directions"),
        (Clipboard::RemoteToLocal, "Remote to local"),
        (Clipboard::LocalToRemote, "Local to remote"),
        (Clipboard::Off, "Off"),
    ]
}

fn color_depth_items() -> &'static [(u8, &'static str)] {
    &[(16, "16 bit"), (24, "24 bit"), (32, "32 bit")]
}

fn quality_items() -> &'static [(Quality, &'static str)] {
    &[
        (Quality::Auto, "Auto"),
        (Quality::Best, "Best"),
        (Quality::Good, "Good"),
        (Quality::Fast, "Fast"),
    ]
}

fn scaling_items() -> &'static [(Scaling, &'static str)] {
    &[
        (Scaling::Fit, "Fit"),
        (Scaling::Native, "100%"),
        (Scaling::Fill, "Fill"),
    ]
}

include!("editor/rdp/drive_access.rs");

pub(crate) fn rdp_enable_switch(
    ui: &mut Ui,
    draft: &mut Option<RdpProfile>,
    defaults: &crate::config::RemoteDesktopSettings,
    palette: &ThemePalette,
) -> Response {
    let mut profile = draft.clone().unwrap_or_else(|| new_rdp_profile(defaults));
    let response = ui
        .allocate_ui_with_layout(
            egui::vec2(120.0, 29.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| kit::switch(ui, &mut profile.enabled, "Enable RDP", None, palette),
        )
        .inner;
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
    response
}

pub(crate) fn vnc_enable_switch(
    ui: &mut Ui,
    draft: &mut Option<VncProfile>,
    host: &str,
    defaults: &crate::config::RemoteDesktopSettings,
    palette: &ThemePalette,
) -> Response {
    let mut profile = draft
        .clone()
        .unwrap_or_else(|| new_vnc_profile(host, defaults));
    let response = ui
        .allocate_ui_with_layout(
            egui::vec2(120.0, 29.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| kit::switch(ui, &mut profile.enabled, "Enable VNC", None, palette),
        )
        .inner;
    if draft.is_some() || profile.enabled {
        *draft = Some(profile);
    }
    response
}

include!("editor/rdp/connection.rs");
include!("editor/rdp/credentials.rs");
include!("editor/rdp/display.rs");
include!("editor/rdp/input.rs");
include!("editor/rdp/devices.rs");
include!("editor/vnc/connection.rs");
include!("editor/vnc/credentials.rs");
include!("editor/vnc/display.rs");
include!("editor/vnc/behavior.rs");
include!("editor/vnc/advanced.rs");
include!("editor/vnc/notes.rs");

#[derive(Default)]
pub(crate) struct PasswordDraft {
    pub value: zeroize::Zeroizing<String>,
    reveal: bool,
}

impl PasswordDraft {
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        reference: &mut Option<String>,
        palette: &ThemePalette,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Password").size(12.0).color(palette.text_secondary));
            if reference.is_some() {
                ui.label(RichText::new(crate::lucide::CHECK).color(palette.success));
                if kit::destructive_button(ui, "Forget saved password", palette).clicked() {
                    *reference = None;
                    self.value = Default::default();
                }
            }
            let toggle = if self.reveal { "Hide" } else { "Show" };
            if kit::compact_button(ui, toggle, palette).clicked() {
                self.reveal = !self.reveal;
            }
        });

        let hint = if reference.is_some() {
            "Enter a replacement password"
        } else {
            "Enter password"
        };
        let response = kit::text_field(ui, &mut self.value, hint, !self.reveal, palette);
        // egui keeps an undo copy even in password mode.
        let mut state = egui::TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
        state.clear_undoer();
        egui::TextEdit::store_state(ui.ctx(), response.id, state);
    }
}

#[cfg(test)]
mod tests {
    use super::{new_rdp_profile, new_vnc_profile, vnc_port};
    use crate::{
        config::RemoteDesktopSettings,
        remote_desktop::profile::{Clipboard, Quality},
    };

    #[test]
    fn accepts_ports_and_displays_for_the_configured_host() {
        assert_eq!(vnc_port("5901", "example.invalid"), Some(5901));
        assert_eq!(vnc_port(":1", "example.invalid"), Some(5901));
        assert_eq!(vnc_port("EXAMPLE.invalid:2", "example.invalid"), Some(5902));
        assert_eq!(vnc_port("[::1]:3", "::1"), Some(5903));
        assert_eq!(vnc_port("::1", "::1"), None);
        assert_eq!(vnc_port("other.invalid:1", "example.invalid"), None);
        assert_eq!(vnc_port("0", "::1"), None);
        assert_eq!(vnc_port(":65535", "::1"), None);
    }

    #[test]
    fn new_vnc_profiles_tunnel_only_for_public_or_unknown_hosts() {
        let defaults = RemoteDesktopSettings::default();
        assert!(!new_vnc_profile("192.168.1.12", &defaults).tunnel_via_ssh);
        assert!(new_vnc_profile("100.94.20.30", &defaults).tunnel_via_ssh);
        assert!(new_vnc_profile("vnc.example.test", &defaults).tunnel_via_ssh);
    }

    #[test]
    fn new_remote_profiles_use_global_quality_and_clipboard_defaults() {
        let defaults = RemoteDesktopSettings {
            default_quality: Quality::Fast,
            default_clipboard: Clipboard::RemoteToLocal,
            default_scaling: super::Scaling::Native,
            default_auto_reconnect: false,
            ..RemoteDesktopSettings::default()
        };
        let rdp = new_rdp_profile(&defaults);
        let vnc = new_vnc_profile("192.168.1.12", &defaults);

        assert_eq!(rdp.quality, Quality::Fast);
        assert_eq!(rdp.clipboard, Clipboard::RemoteToLocal);
        assert_eq!(rdp.scaling, super::Scaling::Native);
        assert!(!rdp.auto_reconnect);
        assert_eq!(vnc.quality, Quality::Fast);
        assert_eq!(vnc.clipboard, Clipboard::RemoteToLocal);
        assert_eq!(vnc.scaling, super::Scaling::Native);
        assert!(!vnc.auto_reconnect);
    }
}
