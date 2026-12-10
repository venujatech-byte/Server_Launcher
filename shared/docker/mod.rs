//! Shared Docker feature used by the Linux and Windows desktop editions.

mod archives;
mod builds;
mod compose;
mod compose_actions;
mod containers;
mod context_upload;
mod create;
mod dockerize;
mod dockerize_templates;
mod dockerize_files;
mod dockerize_remote_files;
pub mod dockerize_review;
mod exec;
mod image_actions;
mod image_catalog;
mod inventory;
mod images;
pub mod jobs;
mod jobs_view;
mod lifecycle;
mod logs;
mod maintenance;
mod networks;
pub mod page;
mod registry;
mod stats;
mod tunnel;
mod volumes;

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
use transport::command;
use transport::discovery;
use transport::engine;
use transport::events;
use transport::parsers;
use transport::ssh_engine;
pub(crate) use transport::sudo;
