//! Shared Docker feature used by the Linux and Windows desktop editions.

mod builds;
mod compose;
mod containers;
mod context_upload;
mod dockerize;
mod inventory;
mod images;
pub mod jobs;
mod maintenance;
mod networks;
pub mod page;
mod volumes;
mod ui_kit;

#[cfg(test)]
mod tests;
mod transport;

pub use command::{quote_posix, DockerCommand, EngineTarget};
pub use discovery::{classify_probe_failure, LocalEngineDiscovery, ProbeFailure};
pub use parsers::{bound_output, parse_formatted_bytes, parse_formatted_percent, parse_inspect,
    parse_json_lines, FormattedValue};
pub use ssh_engine::{remote_docker_command, SshDockerFailure, SshEngine};

use command::CLEARED_DOCKER_ENV;
use discovery::{discover_local_engine, engine_block_reason, parse_json_output};
use engine::{stop_stream, Engine};
use parsers::valid_container_id;
use ssh_engine::{remote_binary_command, remote_query_command};
pub(crate) use transport::capture::SshReadDeadline;
use transport::command;
use transport::discovery;
use transport::engine;
use transport::events;
use transport::parsers;
use transport::ssh_engine;
pub(crate) use transport::sudo;
use containers::dialog_create_container as create;
use containers::dialog_lifecycle as lifecycle;
use containers::tab_logs as logs;
use containers::tab_stats as stats;
use containers::tab_exec as exec;
use containers::preview as tunnel;
use images::dialog_actions as image_actions;
use images::archives;
use images::registry;

use compose::actions as compose_actions;

use jobs::view as jobs_view;
use dockerize::files as dockerize_files;
use dockerize::remote_files as dockerize_remote_files;
use dockerize::templates as dockerize_templates;
pub use dockerize::review as dockerize_review;
