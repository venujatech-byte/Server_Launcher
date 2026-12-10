//! Shared Docker feature used by the Linux and Windows desktop editions.

#[path = "docker/archives.rs"]
mod archives;
#[path = "docker/builds/mod.rs"]
mod builds;
#[path = "docker/compose/mod.rs"]
mod compose;
#[path = "docker/compose_actions/mod.rs"]
mod compose_actions;
#[path = "docker/containers.rs"]
mod containers;
#[path = "docker/context_upload/mod.rs"]
mod context_upload;
#[path = "docker/create.rs"]
mod create;
#[path = "docker/dockerize.rs"]
mod dockerize;
#[path = "docker/dockerize_templates.rs"]
mod dockerize_templates;
#[path = "docker/dockerize_files.rs"]
mod dockerize_files;
#[path = "docker/dockerize_remote_files.rs"]
mod dockerize_remote_files;
#[path = "docker/dockerize_review/mod.rs"]
pub mod dockerize_review;
#[path = "docker/events.rs"]
mod events;
#[path = "docker/exec.rs"]
mod exec;
#[path = "docker/image_actions.rs"]
mod image_actions;
#[path = "docker/image_catalog.rs"]
mod image_catalog;
#[path = "docker/inventory.rs"]
mod inventory;
#[path = "docker/images.rs"]
mod images;
#[path = "docker/jobs/mod.rs"]
pub mod jobs;
#[path = "docker/jobs_view/mod.rs"]
mod jobs_view;
#[path = "docker/lifecycle.rs"]
mod lifecycle;
#[path = "docker/logs.rs"]
mod logs;
#[path = "docker/maintenance.rs"]
mod maintenance;
#[path = "docker/networks/mod.rs"]
mod networks;
#[path = "docker/page/mod.rs"]
pub mod page;
#[path = "docker/registry.rs"]
mod registry;
#[path = "docker/sudo.rs"]
pub(crate) mod sudo;
#[path = "docker/stats.rs"]
mod stats;
#[path = "docker/tunnel.rs"]
mod tunnel;
#[path = "docker/volumes/mod.rs"]
mod volumes;

#[path = "docker/command.rs"]
mod command;
#[path = "docker/discovery.rs"]
mod discovery;
#[path = "docker/engine.rs"]
mod engine;
#[path = "docker/parsers.rs"]
mod parsers;
#[path = "docker/ssh_engine.rs"]
mod ssh_engine;
#[cfg(test)]
#[path = "docker/tests.rs"]
mod tests;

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
