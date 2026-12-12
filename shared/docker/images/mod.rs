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

pub(super) use backend::{dependents, inspect_image, validate_id};
use super::{page, Engine};
use super::ui_kit::requests::Read;
use backend::{inventory, matches_key, Inventory};
use egui::Ui;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter {
    #[default]
    All,
    InUse,
    Unused,
}

#[derive(Default, PartialEq)]
enum Tab {
    #[default]
    Overview,
    Layers,
    History,
}

#[derive(Default)]
pub struct Images {
    filter: Filter,
    tab: Tab,
    query: String,
    current: Option<Inventory>,
    visible: page::FilteredIndex<Filter>,
    pending: Option<Read<Inventory>>,
    error: Option<String>,
    selected: Option<(String, String, String)>,
    inspect: Option<Result<Value, String>>,
    tag_review: Option<mutation::TagReview>,
    inspect_pending: Option<Read<Value>>,
    history: Option<Result<Vec<Value>, String>>,
    history_pending: Option<Read<Vec<Value>>>,
    updated: Option<Instant>,
    revision: u64,
    focus: Option<(String, String)>,
}

impl Images {
    pub(super) fn focus(&mut self, id: String, tag: String) {
        self.filter = Filter::All;
        self.tab = Tab::default();
        self.query.clear();
        self.focus = Some((id, tag));
        self.invalidate();
    }
    pub fn count(&self) -> Option<usize> {
        self.current
            .as_ref()
            .map(|inventory| inventory.images.len())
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
        if let Some(result) = Read::poll(&mut self.pending) {
            match result {
                Ok(inventory) => {
                    self.reconcile_selection(&inventory);
                    self.error = None;
                    let focus = if stale { None } else { self.focus.take() };
                    if let Some((id, tag)) = focus {
                        let mut matching = inventory.images.iter().filter(|image| image.id == id);
                        let preferred = matching
                            .clone()
                            .find(|image| format!("{}:{}", image.repository, image.tag) == tag)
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
                    self.visible.invalidate();
                }
                Err(error) => self.error = Some(error),
            }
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
        if !stale && self.pending.is_none() && (self.updated.is_none() || self.revision != revision) {
            let wait = self.updated.map_or(Duration::ZERO, |then| {
                Duration::from_secs(1).saturating_sub(then.elapsed())
            });
            if wait.is_zero() {
                self.revision = revision;
                self.updated = Some(Instant::now());
                self.pending = Some(Read::start(ui, engine, inventory));
            } else {
                ui.ctx().request_repaint_after(wait);
            }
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
