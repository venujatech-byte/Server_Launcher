//! Read image inventory and inspection data for the Images tab.

pub(super) mod dialog_actions;
mod catalog;
mod catalog_backend;
pub(super) mod archives;
pub(super) mod registry;

mod backend;
mod details;
mod dialog_confirm_remove;
mod dialog_export;
mod dialog_import;
mod dialog_login;
mod dialog_pull_image;
mod dialog_push;
mod dialog_tag;
mod mutation;
mod tab_history;
mod tab_layers;
mod tab_overview;
mod view;
#[cfg(test)]
mod tests;

pub(super) use backend::{dependents, validate_id};
use super::{page, Engine};
use super::ui_kit::{requests::{refresh_due, Read}, UsageFilter};
use backend::{inventory, matches_key, Inventory};
use egui::Ui;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Default, PartialEq)]
enum Tab {
    #[default]
    Overview,
    Layers,
    History,
}

#[derive(Default)]
pub struct Images {
    filter: UsageFilter,
    tab: Tab,
    query: String,
    current: Option<Inventory>,
    visible: page::FilteredIndex<UsageFilter>,
    pending: Option<Read<Inventory>>,
    pub(super) error: Option<String>,
    selected: Option<(String, String, String)>,
    inspect: Option<Result<Value, String>>,
    tag_review: Option<mutation::TagReview>,
    inspect_pending: Option<Read<Value>>,
    history: Option<Result<Vec<Value>, String>>,
    history_pending: Option<Read<Vec<Value>>>,
    updated: Option<(Instant, u64)>,
    focus: Option<(String, String)>,
}

impl Images {
    pub(super) fn focus(&mut self, id: String, tag: String) {
        self.filter = UsageFilter::All;
        self.tab = Tab::default();
        self.query.clear();
        // Only an inventory requested after the build can resolve this handoff.
        self.pending = None;
        self.select(None);
        self.focus = Some((id, tag));
        self.invalidate();
    }
    pub fn invalidate(&mut self) {
        self.updated = None;
    }

    fn pause_details(&mut self) {
        self.inspect_pending = None;
        self.history_pending = None;
    }

    pub(super) fn pause_reads(&mut self) {
        self.pause_details();
        if self.pending.take().is_some() {
            self.invalidate();
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        revision: u64,
        actions: &mut super::image_actions::ImageActions,
        stale: bool,
        tabs: Option<egui::Rect>,
    ) {
        if let Some(inventory) = Read::poll_inventory(&mut self.pending, &mut self.error, &mut self.visible) {
            self.reconcile_selection(&inventory);
            let focus = if stale { None } else { self.focus.take() };
            if let Some((id, tag)) = focus {
                let mut matching = inventory.images.iter().filter(|image| image.id == id);
                let requested = registry::Destination::parse(&tag);
                let preferred = matching
                    .clone()
                    .find(|image| {
                        let reference = format!("{}:{}", image.repository, image.tag);
                        requested.is_some() && registry::Destination::parse(&reference) == requested
                    })
                    .or_else(|| matching.next());
                self.select(
                    preferred.map(|image| {
                        (
                            image.id.clone(),
                            image.repository.clone(),
                            image.tag.clone(),
                        )
                    }),
                );
                if preferred.is_none() {
                    self.error =
                        Some(format!("Built image {id} is unavailable on this engine."));
                }
            }
            self.current = Some(inventory);
        }
        if let Some(result) = Read::poll(&mut self.inspect_pending) {
            self.tag_review = self.selected.as_ref().and_then(|(_, repo, tag)| {
                mutation::TagReview::new(result.as_ref().ok()?, repo, tag)
            });
            self.inspect = Some(result);
        }
        if let Some(result) = Read::poll(&mut self.history_pending) {
            self.history = Some(result);
        }
        if !stale && self.pending.is_none()
            && refresh_due(ui, &mut self.updated, revision, Duration::from_secs(1))
        {
            self.pending = Some(Read::start(ui, engine, inventory));
        }

        let mut chosen = None;
        page::resource_panes(ui, tabs, |ui, pane| match pane {
            page::Pane::List => chosen = self.list(ui, stale),
            page::Pane::Detail => self.details(ui, engine, actions, stale),
        });
        if chosen.is_some() {
            self.select(chosen);
            ui.ctx().request_repaint();
        }
    }

    fn reconcile_selection(&mut self, inventory: &Inventory) {
        let Some(key) = &self.selected else { return };
        if !inventory.images.iter().any(|image| matches_key(image, key)) {
            self.select(None);
            return;
        }
        // Tags can change without changing the image ID or its layer history.
        let selected_id = |image: &&backend::Image| image.id == key.0;
        let previous = self.current.iter().flat_map(|list| &list.images).filter(selected_id);
        let current = inventory.images.iter().filter(selected_id);
        if previous.ne(current) {
            self.inspect_pending = None;
            self.inspect = None;
            self.tag_review = None;
        }
    }

    fn select(&mut self, key: Option<(String, String, String)>) {
        self.inspect = None;
        self.tag_review = None;
        self.history = None;
        self.pause_details();
        self.selected = key;
    }

}
