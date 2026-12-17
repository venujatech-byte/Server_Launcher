use egui::{pos2, Align, Align2, Layout, Rect, Vec2};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdbScreenMirrorMode {
    #[default]
    BuiltIn,
    Scrcpy,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdbSubTab {
    #[default]
    Overview,
    ScreenShare,
    Messages,
    Calls,
    Photos,
    Notifications,
    Storage,
    Apps,
    Clipboard,
    Terminal,
    Wireless,
    Firmware,
}

#[allow(dead_code)]
impl AdbSubTab {
    pub fn all() -> &'static [AdbSubTab] {
        &[
            AdbSubTab::Overview,
            AdbSubTab::ScreenShare,
            AdbSubTab::Messages,
            AdbSubTab::Calls,
            AdbSubTab::Photos,
            AdbSubTab::Notifications,
            AdbSubTab::Storage,
            AdbSubTab::Apps,
            AdbSubTab::Clipboard,
            AdbSubTab::Terminal,
            AdbSubTab::Wireless,
            AdbSubTab::Firmware,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            AdbSubTab::Overview => "Overview",
            AdbSubTab::ScreenShare => "Screen Share",
            AdbSubTab::Messages => "Messages",
            AdbSubTab::Calls => "Calls",
            AdbSubTab::Photos => "Photos",
            AdbSubTab::Notifications => "Notifications",
            AdbSubTab::Storage => "Storage",
            AdbSubTab::Apps => "Apps",
            AdbSubTab::Clipboard => "Clipboard",
            AdbSubTab::Terminal => "Terminal",
            AdbSubTab::Wireless => "Wireless",
            AdbSubTab::Firmware => "Firmware",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            AdbSubTab::Overview => crate::lucide::SMARTPHONE,
            AdbSubTab::ScreenShare => crate::lucide::SCREEN_SHARE,
            AdbSubTab::Messages => crate::lucide::MESSAGE_SQUARE,
            AdbSubTab::Calls => crate::lucide::PHONE,
            AdbSubTab::Photos => crate::lucide::IMAGE,
            AdbSubTab::Notifications => crate::lucide::BELL,
            AdbSubTab::Storage => crate::lucide::STORAGE,
            AdbSubTab::Apps => crate::lucide::LAYOUT_GRID,
            AdbSubTab::Clipboard => crate::lucide::CLIPBOARD,
            AdbSubTab::Terminal => crate::lucide::TERMINAL,
            AdbSubTab::Wireless => crate::lucide::WIFI,
            AdbSubTab::Firmware => crate::lucide::ZAP,
        }
    }
}

include!("device_selector_popup.rs");
include!("add_device_popup.rs");
include!("cockpit.rs");
