//! Coordinates engine discovery, the Docker navigation, and the active resource view.

mod connection;
mod dialog_restart;
mod dialog_sudo;
mod header;
mod install;
mod view;
mod workspace;
use super::ui_kit as widgets;
#[cfg(test)]
mod tests;

pub use widgets::set_theme;
pub(super) use connection::discover_build_engine;
pub(super) use widgets::{action_clicked, cell, code, column, detail_header, detail_tab, dialog, dialog_style, filter, focus_button, inventory_status, match_widgets, panel, primary,
    resource_panes, row_menu, search, status_dot, table_header, table_label, table_row, theme, theme_for, tile, truncated, FilteredIndex, Pane};

use connection::{Connection, PendingProbe};
use super::{events::{EventState, Events}, ssh_engine::QuerySession, sudo::Secret, Engine};
use crate::config::SshRemoteHost;
use egui::{Frame, RichText, Ui};
use std::collections::{BTreeSet, HashMap};
use std::time::Instant;
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum View {
    #[default]
    Containers,
    Images,
    Builds,
    Compose,
    Volumes,
    Networks,
    Jobs,
}

const VIEWS: &[(View, &str)] = &[
    (View::Containers, "Containers"),
    (View::Images, "Images"),
    (View::Builds, "Builds"),
    (View::Compose, "Compose"),
    (View::Volumes, "Volumes"),
    (View::Networks, "Networks"),
    (View::Jobs, "Jobs"),
];

#[derive(Clone, Copy)]
pub(super) enum ImageHandoff {
    View,
    Create {
        published: u16,
        container: u16,
        exposed: bool,
    },
    Tag,
    Push,
}

pub(super) struct BuiltImageHandoff {
    pub(super) machine: String,
    pub(super) binding: Option<String>,
    pub(super) target: super::jobs::JobTarget,
    pub(super) id: String,
    pub(super) tag: String,
    pub(super) action: ImageHandoff,
}

#[derive(Default)]
pub struct DockerPage {
    hidden: bool,
    target: String,
    pending: Option<PendingProbe>,
    recheck: bool,
    ssh_refresh: Option<String>,
    connection: Option<Connection>,
    probe_failure: Option<(&'static str, String)>,
    inventory_cache: HashMap<String, CachedInventory>,
    verified_at: Option<Instant>,
    sudo_hosts: BTreeSet<String>,
    sudo_hosts_changed: bool,
    sudo_passwords: HashMap<String, Secret>,
    ssh_queries: HashMap<String, QuerySession>,
    sudo_prompt: bool,
    pub(in crate::docker) local_polkit: bool,
    restart_confirm: bool,
    sudo_input: Zeroizing<String>,
    events: Option<Events>,
    view: View,
    containers: super::containers::Containers,
    images: super::images::Images,
    image_actions: super::image_actions::ImageActions,
    builds: super::builds::Builds,
    compose: super::compose::Compose,
    volumes: super::volumes::Volumes,
    networks: super::networks::Networks,
    lifecycle: super::lifecycle::Lifecycle,
    jobs: super::jobs::JobQueue,
    jobs_view: super::jobs_view::JobsView,
    maintenance: super::maintenance::Maintenance,
    installer: install::Installer,
    create: super::create::Create,
    creation_jobs: super::jobs::Mutations,
    dockerize_handoff: Option<BuiltImageHandoff>,
    dockerize_existing: Option<ExistingBuildHandoff>,
}

#[derive(Default)]
struct CachedInventory {
    connection: Option<Connection>,
    verified_at: Option<Instant>,
    containers: super::containers::Containers,
    images: super::images::Images,
    compose: super::compose::Compose,
    volumes: super::volumes::Volumes,
    networks: super::networks::Networks,
}

pub(super) struct ExistingBuildHandoff {
    pub(super) compose_file: Option<&'static str>,
    pub(super) machine: String,
    pub(super) binding: Option<String>,
    pub(super) directory: String,
    pub(super) image: String,
    pub(super) upload: bool,
}

impl DockerPage {
    pub(crate) fn with_sudo_hosts(sudo_hosts: BTreeSet<String>) -> Self {
        let history_path = crate::config::ConfigFile::default_path().with_file_name("docker-jobs.json");
        Self {
            sudo_hosts,
            jobs: super::jobs::JobQueue::with_history(&history_path),
            ..Self::default()
        }
    }

    pub(crate) fn sudo_hosts(&self) -> &BTreeSet<String> {
        &self.sudo_hosts
    }

    pub(crate) fn take_sudo_hosts_changed(&mut self) -> bool {
        std::mem::take(&mut self.sudo_hosts_changed)
    }

    pub(super) fn sudo_password(&self, host: Option<&SshRemoteHost>) -> Option<Secret> {
        let binding = host.map_or_else(|| "local".into(), crate::docker::ssh_engine::profile_binding);
        self.sudo_passwords.get(&binding).cloned()
    }

    pub(crate) fn retain_ssh_profiles(&mut self, hosts: &[SshRemoteHost]) {
        let profiles = hosts.iter().map(crate::docker::ssh_engine::profile_binding).collect::<BTreeSet<_>>();
        self.sudo_passwords.retain(|key, _| key == "local" || profiles.contains(key));
        self.ssh_queries.retain(|key, _| profiles.contains(key));
        self.inventory_cache.retain(|key, _| key == "local" || profiles.contains(key));
        if !self.target.is_empty() && self.target != "local" && !profiles.contains(&self.target) {
            self.target.clear();
            self.pending = None;
            self.probe_failure = None;
            self.pause_workspace();
            self.take_inventory();
        }
    }

    fn take_inventory(&mut self) -> CachedInventory {
        CachedInventory {
            connection: self.connection.take(),
            verified_at: self.verified_at.take(),
            containers: std::mem::take(&mut self.containers),
            images: std::mem::take(&mut self.images),
            compose: std::mem::take(&mut self.compose),
            volumes: std::mem::take(&mut self.volumes),
            networks: std::mem::take(&mut self.networks),
        }
    }

    fn switch_inventory(&mut self, identity: String) {
        // Tear down streams and confirmations before caching a target's display state.
        self.pause_workspace();
        self.probe_failure = None;
        let previous = std::mem::replace(&mut self.target, identity);
        let old = self.take_inventory();
        if !previous.is_empty() && matches!(old.connection, Some(Connection::Online(..))) {
            self.inventory_cache.insert(previous, old);
        }
        if let Some(cached) = self.inventory_cache.remove(&self.target) {
            self.connection = cached.connection;
            self.verified_at = cached.verified_at;
            self.containers = cached.containers;
            self.images = cached.images;
            self.compose = cached.compose;
            self.volumes = cached.volumes;
            self.networks = cached.networks;
        }
    }

    fn apply_connection(&mut self, connection: Connection) {
        match (&self.connection, &connection) {
            (Some(Connection::Online(..)), Connection::Unavailable(
                label @ ("SSH unavailable" | "Engine unavailable" | "Probe failed" | "Docker read timed out"), message
            )) => {
                self.probe_failure = Some((*label, message.clone()));
                return;
            }
            (Some(Connection::Online(_, previous)), Connection::Online(_, verified))
                if previous.job_target() == verified.job_target() => {}
            (Some(Connection::Online(..)), _) => { self.take_inventory(); }
            _ => {}
        }
        self.probe_failure = None;
        if matches!(connection, Connection::Online(..)) {
            self.verified_at = Some(Instant::now());
        }
        self.connection = Some(connection);
    }

    pub(super) fn ssh_query(&mut self, host: Option<&SshRemoteHost>) -> QuerySession {
        if let Some(host) = host.filter(|_| cfg!(unix)) {
            return self.ssh_queries.entry(crate::docker::ssh_engine::profile_binding(host))
                .or_insert_with(QuerySession::new).clone();
        }
        QuerySession::default()
    }

    pub(super) fn submit_dockerize(
        &mut self,
        engine: Engine,
        directory: String,
        image: String,
        context: super::builds::ReviewedContext,
        console: (super::builds::ServerConsole, egui::Context),
    ) -> Result<super::jobs::Job, String> {
        let (console, ctx) = console;
        self.jobs.wake_on_change(move || ctx.request_repaint());
        self.builds
            .submit_dockerize(&mut self.jobs, engine, directory, image, context, console)
    }

    pub(super) fn queue_image_handoff(&mut self, handoff: BuiltImageHandoff) {
        self.dockerize_existing = None;
        self.dockerize_handoff = Some(handoff);
        self.recheck = true;
    }

    pub(super) fn queue_existing_build(&mut self, handoff: ExistingBuildHandoff) {
        self.dockerize_handoff = None;
        self.dockerize_existing = Some(handoff);
        self.recheck = true;
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn cold_close_queue(&mut self) -> Option<&mut super::jobs::JobQueue> {
        self.jobs.untouched().then_some(&mut self.jobs)
    }

    pub(crate) fn has_active_jobs(&self) -> bool {
        self.jobs.records().iter().any(|job| job.snapshot().state.active())
    }

    pub(crate) fn retry_job_history(&mut self, ctx: &egui::Context) {
        self.jobs.retry_history(ctx);
    }

    pub(crate) fn recheck_engine(&mut self) {
        self.recheck = true;
    }

    pub(crate) fn record_engine_restart(
        &mut self,
        host: Option<&SshRemoteHost>,
        started: std::time::SystemTime,
        result: Result<&str, &str>,
    ) {
        self.jobs.record_engine_restart(
            super::jobs::JobTarget::machine_name(host),
            host.map(|host| host.id.as_str()),
            started,
            result,
        );
    }

    pub fn take_lifecycle_notification(&mut self) -> Option<(String, bool)> {
        self.lifecycle.take_notification()
    }

    pub fn stop_events(&mut self) {
        // Both editions call this on every frame outside the Docker page.
        if !self.hidden {
            self.hidden = true;
            self.dockerize_handoff = None;
            self.dockerize_existing = None;
            self.pause_workspace();
        }
    }

    fn pause_workspace(&mut self) {
        self.sudo_prompt = false;
        self.sudo_input.zeroize();
        self.recheck |= self.pending.take().is_some();
        self.events = None;
        self.jobs_view.disconnected();
        self.restart_confirm = false;
        self.installer.close_review();
        self.pause_resources();
    }
}
