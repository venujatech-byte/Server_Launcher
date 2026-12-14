// The theme and journal fields as represented by the running app.
use crate::{config::ConfigFile, theme::ThemeMode};

pub(super) struct RuntimeSettings {
    pub(super) theme: ThemeMode,
    pub(super) journal_refresh_interval: u32,
}

impl RuntimeSettings {
    pub(super) fn load(config: &ConfigFile) -> Self {
        Self {
            theme: config
                .theme
                .as_deref()
                .map(ThemeMode::from_id_str)
                .unwrap_or_default(),
            journal_refresh_interval: config.journal_refresh_interval.unwrap_or(0),
        }
    }

    pub(super) fn saved_fields(&self) -> (Option<String>, Option<u32>) {
        (
            Some(self.theme.id_str().to_owned()),
            Some(self.journal_refresh_interval),
        )
    }
}
