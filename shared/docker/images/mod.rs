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
use super::{containers::{poll, spawn}, page, Engine};
use backend::{inventory, matches_key, Inventory};
use egui::Ui;
use serde_json::Value;
use std::{sync::mpsc::Receiver, time::{Duration, Instant}};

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
    pending: Option<Receiver<Result<Inventory, String>>>,
    error: Option<String>,
    selected: Option<(String, String, String)>,
    inspect: Option<Result<Value, String>>,
    inspect_pending: Option<Receiver<Result<Value, String>>>,
    history: Option<Result<Vec<Value>, String>>,
    history_pending: Option<Receiver<Result<Vec<Value>, String>>>,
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

    pub fn render(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        revision: u64,
        actions: &mut super::image_actions::ImageActions,
        stale: bool,
        tabs: Option<egui::Rect>,
    ) {
        if let Some(result) = poll(&mut self.pending) {
            match result {
                Ok(inventory) => {
                    if self.selected.as_ref().is_some_and(|key| {
                        !inventory.images.iter().any(|image| matches_key(image, key))
                    }) {
                        self.select(ui, engine, None);
                    }
                    self.error = None;
                    let focus = if stale { None } else { self.focus.take() };
                    if let Some((id, tag)) = focus {
                        let mut matching = inventory.images.iter().filter(|image| image.id == id);
                        let preferred = matching
                            .clone()
                            .find(|image| format!("{}:{}", image.repository, image.tag) == tag)
                            .or_else(|| matching.next());
                        self.select(
                            ui,
                            engine,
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
        if let Some(result) = poll(&mut self.inspect_pending) {
            self.inspect = Some(result);
        }
        if let Some(result) = poll(&mut self.history_pending) {
            self.history = Some(result);
        }
        if !stale && self.pending.is_none() && (self.updated.is_none() || self.revision != revision) {
            let wait = self.updated.map_or(Duration::ZERO, |then| {
                Duration::from_secs(1).saturating_sub(then.elapsed())
            });
            if wait.is_zero() {
                self.revision = revision;
                self.updated = Some(Instant::now());
                self.pending = Some(spawn(ui, engine, inventory));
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
            self.select(ui, engine, chosen);
        }
    }

    fn select(&mut self, ui: &Ui, engine: &Engine, key: Option<(String, String, String)>) {
        self.inspect = None;
        self.history = None;
        self.history_pending = None;
        self.inspect_pending = key.as_ref().map(|(id, _, _)| {
            let id = id.clone();
            spawn(ui, engine, move |engine| {
                validate_id(&id)?;
                inspect_image(&engine, &id)
            })
        });
        self.selected = key;
    }

}
