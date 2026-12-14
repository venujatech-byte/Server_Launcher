use std::collections::HashMap;
use std::path::PathBuf;

include!("../../../shared/apps/model.rs");

impl AppSource {
    pub fn matches_filter(&self, filter: AppFilter) -> bool {
        match filter {
            AppFilter::All => true,
            AppFilter::GuiApps => matches!(
                self,
                AppSource::Desktop | AppSource::Flatpak | AppSource::Appx | AppSource::ChromePwa
            ),
            AppFilter::Flatpak => matches!(self, AppSource::Flatpak),
            AppFilter::SystemPackages => matches!(
                self,
                AppSource::DnfRpm
                    | AppSource::AptDpkg
                    | AppSource::Pacman
                    | AppSource::Snap
                    | AppSource::Win32
                    | AppSource::Winget
                    | AppSource::Scoop
                    | AppSource::Choco
            ),
            AppFilter::WebApps => matches!(self, AppSource::ChromePwa),
            AppFilter::Repos => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppFilter {
    All,
    GuiApps,
    Flatpak,
    SystemPackages,
    WebApps,
    Repos,
}

impl AppFilter {
    pub fn all() -> &'static [AppFilter] {
        &[
            AppFilter::All,
            AppFilter::GuiApps,
            AppFilter::Flatpak,
            AppFilter::SystemPackages,
            AppFilter::WebApps,
            AppFilter::Repos,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            AppFilter::All => "All",
            AppFilter::GuiApps => "GUI Apps",
            AppFilter::Flatpak => "Flatpak",
            AppFilter::SystemPackages => "System Packages",
            AppFilter::WebApps => "Web Apps (Chrome)",
            AppFilter::Repos => "Repos",
        }
    }
}
