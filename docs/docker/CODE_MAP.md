# Docker code map

Both editions load [the shared Docker module](../../shared/docker/mod.rs).
The paths below are relative to `shared/docker/`.

| Tab or popup | UI file | Backend file |
| --- | --- | --- |
| Docker header and engine menu | `page/header.rs` | `page/connection.rs`, `transport/discovery.rs`, `transport/ssh_engine/mod.rs`, `transport/ssh_engine/probe.rs` |
| Docker installation review | `page/install/dialog_review.rs` | `page/install/backend/mod.rs`, `page/install/backend/target.rs`, `page/install/backend/scan.rs`, `page/install/backend/cli.rs`, `page/install/backend/engine.rs` |
| Docker installation progress | `page/install/dialog_progress.rs` | `page/install/mod.rs`, `page/install/backend/mod.rs`, `page/install/backend/target.rs` |
| Restart Docker confirmation | `page/dialog_restart.rs` | Edition-specific Docker branch in `src/app.rs` |
| Docker sudo password | `page/dialog_sudo.rs` | `page/connection.rs`, `transport/sudo.rs` |
| Workspace navigation | `page/view.rs`, `page/workspace.rs` | `page/connection.rs`, `transport/events/mod.rs`, `transport/events/record.rs` |
| Containers list and menu | `containers/view/mod.rs`, `containers/row_menu.rs` | `containers/backend.rs` |
| Container Overview | `containers/tab_overview.rs`, `containers/tab_stats/overview.rs`, `containers/preview/mod.rs` | `containers/backend.rs`, `containers/preview/backend.rs`, `containers/stats_backend.rs` |
| Container Logs | `containers/tab_logs.rs`, `containers/log_view/mod.rs`, `containers/log_view/controls.rs`, `containers/log_entry.rs` | `containers/logs_backend.rs`, `containers/log_model.rs`, `transport/engine.rs` |
| Container Stats | `containers/tab_stats/mod.rs`, `containers/stats_charts.rs` | `containers/stats_backend.rs`, `transport/engine.rs` |
| Container Exec | `containers/tab_exec.rs` | `containers/exec_backend.rs`, `transport/command.rs` |
| New Container | `containers/dialog_create_container/mod.rs`, `containers/dialog_create_container/fields.rs`, `containers/dialog_create_container/bindings.rs` | `containers/create_backend/mod.rs`, `jobs/queue.rs` |
| Container lifecycle review | `containers/lifecycle_controls.rs`, `containers/dialog_lifecycle/mod.rs` | `containers/lifecycle_backend.rs`, `jobs/queue.rs` |
| Rename container | `containers/dialog_rename.rs` | `containers/lifecycle_backend.rs` |
| Remove container | `containers/dialog_remove.rs` | `containers/lifecycle_backend.rs` |
| Image list | `images/view.rs` | `images/backend.rs`, `inventory.rs` |
| Image action buttons and confirmation dispatch | `images/dialog_actions/controls.rs`, `images/dialog_actions/mod.rs` | `images/mutation.rs`, `jobs/mutations.rs` |
| Image Overview | `images/tab_overview.rs` | `images/backend.rs` |
| Image Layers | `images/tab_layers.rs` | `images/backend.rs` |
| Image History | `images/tab_history.rs` | `images/backend.rs` |
| Pull Image and catalog search | `images/dialog_pull_image.rs`, `images/catalog.rs` | `images/catalog_backend.rs`, `images/mutation.rs` |
| Tag Image | `images/dialog_tag.rs` | `images/mutation.rs` |
| Remove Image or tag | `images/dialog_confirm_remove.rs` | `images/mutation.rs`, `images/backend.rs` |
| Registry Login | `images/dialog_login.rs` | `images/registry.rs` |
| Push Image | `images/dialog_push.rs` | `images/registry.rs` |
| Import image archive | `images/dialog_import.rs` | `images/archives/mod.rs` |
| Export image archive | `images/dialog_export.rs` | `images/archives/mod.rs` |
| Build history and New Build | `builds/history.rs`, `builds/dialog_build.rs`, `builds/upload_review.rs` | `builds/runner.rs`, `builds/spec.rs`, `context_upload/mod.rs`, `context_upload/paths.rs` |
| Build Dockerfile | `builds/tab_dockerfile.rs` | `builds/runner.rs` |
| Build Context | `builds/tab_context.rs` | `builds/spec.rs`, `context_upload/mod.rs`, `context_upload/paths.rs` |
| Build log | `builds/tab_log.rs` | `builds/progress.rs`, `jobs/output.rs` |
| Compose projects | `compose/view.rs` | `compose/projects.rs`, `compose/transport.rs` |
| Compose Services | `compose/tab_services.rs` | `compose/review.rs`, `compose/ports.rs`, `compose/projects.rs` |
| Compose Config | `compose/tab_config.rs` | `compose/review.rs`, `compose/ports.rs`, `compose/config_model.rs` |
| Compose Logs | `compose/tab_logs.rs`, `containers/tab_logs.rs` | `compose/actions/preflight.rs`, `containers/logs_backend.rs` |
| Open or create Compose project | `compose/dialog_project.rs` | `compose/projects.rs`, `compose/transport.rs` |
| Compose actions and confirmation | `compose/actions/view.rs`, `compose/actions/dialog_confirm.rs` | `compose/actions/backend.rs`, `compose/actions/preflight.rs`, `jobs/queue.rs` |
| Compose Up resource reuse | `compose/actions/dialog_up.rs` | `compose/actions/preflight.rs` |
| Compose Down removal options | `compose/actions/dialog_down.rs` | `compose/actions/preflight.rs` |
| Volumes list | `volumes/view.rs` | `volumes/backend.rs`, `inventory.rs` |
| Volume action confirmation | `volumes/dialog_confirm.rs`, `ui_kit/forms.rs` | `volumes/actions.rs` |
| Volume overview | `volumes/tab_overview.rs` | `volumes/backend.rs`, `inventory.rs` |
| Create volume | `volumes/dialog_create.rs` | `volumes/actions.rs` |
| Remove volume | `volumes/dialog_remove.rs` | `volumes/actions.rs` |
| Networks list | `networks/view.rs` | `networks/backend.rs`, `inventory.rs` |
| Network action confirmation | `networks/dialog_confirm.rs`, `ui_kit/forms.rs` | `networks/actions.rs` |
| Network overview | `networks/tab_overview.rs` | `networks/backend.rs`, `inventory.rs` |
| Create network | `networks/dialog_create.rs` | `networks/actions.rs` |
| Remove network | `networks/dialog_remove.rs` | `networks/actions.rs` |
| Connect network | `networks/dialog_connect.rs` | `networks/actions.rs` |
| Disconnect network | `networks/dialog_disconnect.rs` | `networks/actions.rs` |
| Jobs list | `jobs/view/list.rs` | `jobs/backend.rs`, `jobs/queue.rs`, `jobs/worker.rs`, `jobs/history.rs` |
| Job details and outcome recheck | `jobs/view/details.rs`, `jobs/view/output/mod.rs`, `jobs/view/tab_steps.rs`, `jobs/view/output/tab_raw.rs` | `jobs/details.rs`, `jobs/view/reconcile.rs`, `jobs/output.rs`, `jobs/build_steps.rs` |
| Disk Usage and Maintenance | `maintenance/dialog_prune.rs`, `maintenance/usage.rs` | `maintenance/backend.rs` |
| Dockerize project and template review | `dockerize/review/dialog_project.rs`, `dockerize/review/form/mod.rs`, `dockerize/review/form/setup.rs`, `dockerize/review/summary.rs`, `dockerize/review/preview.rs` | `dockerize/review/recipe.rs`, `dockerize/backend/mod.rs`, `dockerize/backend/remote.rs`, `dockerize/backend/manifests.rs`, `dockerize/templates/mod.rs`, `dockerize/services/mod.rs`, `dockerize/services/applications.rs`, `dockerize/services/infrastructure.rs` |
| Dockerize file review and save | `dockerize/review/files.rs` | `dockerize/files/mod.rs`, `dockerize/remote_files/mod.rs` |
| Dockerize multi-service review | `dockerize/review/summary.rs` | `compose/mod.rs`, `dockerize/services/infrastructure.rs` |
| Dockerize build review | `dockerize/review/build.rs` | `builds/runner.rs`, `jobs/queue.rs` |

Shared theme and navigation controls live in `ui_kit/mod.rs`. Dialog and form
controls live in `ui_kit/forms.rs`, tables and status indicators in
`ui_kit/table.rs`, and resource panes and cards in `ui_kit/details.rs`. Docker command
construction, SSH transport, local discovery, sudo and events live in
`transport/`. For ownership and timing findings, see [AUDIT.md](AUDIT.md).
