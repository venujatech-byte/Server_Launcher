# Docker audit

Baseline source is `e99a54c1` on `feat/docker-management`. This covers the
shared Docker code and Docker-only paths in both SSH adapters. The expected
load is a desktop operator managing local and SSH engines, including engines
with hundreds of containers. Counts below come from source inspection.
Wall-clock timings and desktop interactions are **not measured**.

| Finding | Evidence (file + function) | Severity | Fix | Expected gain | Status |
| --- | --- | --- | --- | --- | --- |
| H1. Refresh drops the reusable SSH session. | `page/connection.rs::refresh` clears the connection and starts `check_access`. `ssh_engine.rs::SshEngine::discover` creates a private socket directory for every discovery. Context inspect and `remote_connection`'s full info read are serial. A sudo fallback adds a second info read and reuses the same endpoint. | High | Cache SSH transport by profile fingerprint. Resolve the context and read narrow status in one bounded request while preserving pinned endpoints and sudo fallback. | Avoid renegotiation on repeated connection to the same profile and reduce discovery round trips. Timing not measured. | Socket reuse and a combined status probe implemented. Before and after not measured. |
| H2. Idle master expires in 30 seconds. | Both `remote.rs::build_docker_ssh_command` used `ControlPersist=30s`. An open Docker event channel shares the master and keeps it busy. The idle timeout applies once the last channel ends. | Medium | Manage master lifetime with the cached host; stop and reap removed entries. | Fewer cold handshakes after idle periods. Timing not measured. | Idle grace raised to 120 seconds. Before and after not measured. |
| H3. Windows cache is disabled. | `ssh_engine.rs::SshEngine::discover` and `remote_query_command` use no ControlPath on non-Unix. Separate reads launch separate SSH commands. A multi-command script can share a connection even without multiplexing. | High | Batch dependent inventory reads over one connection. Evaluate any persistent protocol using measurements before adopting it. | Fewer Windows SSH connections per inventory refresh. Timing not measured. | Confirmed |
| H4. Inventory reads multiply with container and network counts. | `images.rs::inventory/dependents`, `volumes/inventory.rs::read_inventory/read_attachments`, `networks/inventory.rs::inventory`, `containers.rs::render`, and `compose/projects.rs::list`. Static counts are below. The page dispatches the selected resource view rather than eagerly loading every view. | High | Batch read-only commands, keep validation at mutation time, and preserve partial results only for display. | Fewer serial remote processes and a smaller per-refresh latency floor. Timing not measured. | Confirmed. Images and Volumes now use one request on SSH with direct or noninteractive sudo access. Networks batch the list and container attachments, and keep separate network inspections. Before and after not measured. |
| H5. Discovery and inventory share a total deadline and timeout diagnosis. | `ssh_engine.rs::docker_probe` and `discovery.rs::run_probe` use 15 seconds; `remote.rs::ssh_transport` uses a 5-second connect timeout in both editions. Outer SSH probe timeout maps to a transport error regardless of the stage that stalled. No source evidence identifies DNS, GSSAPI, or login scripts as the cause on an actual host. | High | Separate handshake and command budgets; retry only bounded idempotent reads. Record SSH timing from the approved host before tuning OpenSSH options. | More accurate failure messages and fewer timeouts on large healthy engines. Timing not measured. | Per-read budgets, start-marker diagnosis, and one bounded reset retry implemented. Before and after not measured. |
| H6. Oversize reads fail before parsing, with a misleading error label. | Both `remote.rs::ssh_probe_output_inner` read at most cap + 1 and return `InvalidData`, so the parser never receives truncated JSON. Local Docker reads cap at 1 MiB, regular SSH probes at 4 MiB. The temp file can grow until the child exits or times out, and `docker_probe` classifies limit errors as SSH failures. | High | Enforce output budgets during capture and return a specific limit error. Prefer narrow formats and bounded batches. | Predictable memory and temporary disk use; clearer failures. Timing not measured. | Docker-only capture checked during execution; oversize batches fall back to individual bounded reads. An oversize individual read keeps the explicit limit error. Regression compiled, not executed. |
| H7. Refresh blanks Containers and Images. | `page/connection.rs::refresh` sets the connection to `None` and replaces both views. Other inventories clear on target changes or remain tied to the previous target. No per-target snapshot exists. | High | Show the selected target's last complete snapshot during revalidation, with age and mutations disabled until verified. Evict removed profiles. | Immediate first paint on a cached target. Timing not measured. | Same-target and per-profile stale inventory restoration implemented during revalidation. Before and after not measured. |
| H8. Event invalidation is partially targeted. | `events.rs::EventState::apply` handles image, volume, and network events separately. Every container event invalidates all inventories because use counts, Compose state, and attachments can depend on containers. `Events::start` shares cached SSH and drains up to 32 buffered events per pass. `event_command` resumes at the last cursor; per-view one-second throttles remain. | Medium | Ignore event actions that cannot change inventories and coalesce bursts while retaining dependency invalidation. Refresh all after reconnect. | Fewer reads during Compose and Exec bursts. Timing not measured. | Bounded coalescing and action-aware invalidation implemented. Before and after not measured. |
| H9. Repaint and rendering work continue on some idle paths. | `page/workspace.rs::render_workspace`, `jobs_view/mod.rs::reconcile` and other active-job paths reschedule 250 ms repaints. `containers.rs::list` and `images.rs::list` filter rows during rendering. `logs.rs::render_with` rebuilds text from its byte tail. Probe workers already request repaint on completion and normal inventory work and container Stats/Logs are selected-view gated. | Medium | Notify on meaningful job/stream changes. Cache visible row indexes by inputs, virtualize long lists, and build log text per output revision. | Less allocation and fewer wakeups with idle tabs and long lists. Timing not measured. | Bounded log ring and revision-based text snapshots implemented. Image and container filtering is cached and container rows are virtualized. Job state and captured output request repaint from workers. The visible Jobs tab still refreshes live elapsed time. Before and after not measured. |
| H10. Cancellation, parsing, secrets, and result ownership need follow-through. | `page/mod.rs::render` replaces a previous probe receiver, dropping its late results; `stop_events` drops view streams. `events.rs::start` ignores worker creation failure and its reconnect read has no cancellation. Review of `unwrap`/logging sites found most are mutex or internally established stdio invariants or tests. Additional concrete cases follow. | High | Add fault and cancellation coverage to the confirmed cases. Retain checked parsers, explicit JSON formats, and pinned endpoints. | Smaller failure windows and better diagnostics. Timing not measured. | Partly confirmed |
| A1. Docker ignores credential and policy-only SSH edits as connection identity changes. | `page/mod.rs::render` compares `ssh_credentials.rs::binding`. That binding hashes ID, hostname, username and port. It omits key path, host-key policy and agent choice. The current Docker engine retains the old cloned profile. | High | Add a Docker-specific profile identity to connection and handoff checks so a settings edit invalidates the old snapshot and transport. | Retires stale credentials and SSH policy. | Addressed in source; regression compiled, not executed |
| A2. Obsolete sudo secrets remain cached on Docker target changes. | `page/mod.rs::render` removes passwords after a denied or direct-access result, but never prunes entries when a host disappears. `sudo.rs::Secret` zeroizes when its final owner drops; the session map can retain removed entries. | High | Prune obsolete Docker password entries from the current profile set and keep saved preference compatibility. | Sensitive data retained for less time. | Addressed in source; regression compiled, not executed |
| A3. Event worker startup failure leaves a healthy-looking state. | `events.rs::Events::start` initializes reachable from discovery and ignores the thread builder's result. If creation fails, the seeded state can survive indefinitely without an event worker. | Medium | Surface startup failure as an unreachable event state and let Refresh retry. | Prevent indefinitely optimistic readiness after a worker error. | Addressed in source; regression compiled, not executed |
| A4. Container dependency checks accept incomplete inspect batches on Images. | `images.rs::dependents` validates input IDs but only parses image IDs and names from each response. Unlike Volumes and Networks, it checks neither the returned container IDs nor response count. A partial successful response can be treated as an empty or incomplete dependency list. | High | Require one matching, unique container ID per requested operand before accepting the dependency read. | Fail closed before image removal when dependency evidence is incomplete. | Addressed in source; regression compiled, not executed |
| A5. Compose discovery can report a missing plugin during a connection failure. | `compose/projects.rs::list` maps failed `compose ls` plus failed `compose version` to `PluginUnavailable`. SSH timeout or a dropped session can make both fail with an installed plugin. | Medium | Distinguish a missing command from other failures and keep retries available. | Correct diagnostics and recovery. | Addressed in source; regression compiled, not executed |
| A6. Docker-only process entry points are duplicated across editions. | Both `src/remote.rs` files implement Docker SSH command adapters and process-output wrappers; their lower-level helpers have unrelated SSH and clipboard callers. Both executables originally pointed at `shared/docker.rs`. | Low | Move Docker-only policy and wrappers into shared transport code where feasible. Leave platform adapters and unrelated callers intact. | Fewer duplicate paths to maintain. | Docker SSH command construction consolidated; platform process adapters remain. |

## Static CLI and SSH invocation counts

Counts below are for a successful fresh inventory, excluding event startup,
follow streams, selection-triggered detail reads and explicit job checks.
`N` is the number of containers, `M` the number of networks.

| View | Docker commands | Remote SSH commands before batching |
| --- | --- | --- |
| Containers | 1 list; +1 for a selected detail inspection | Same |
| Images | 1 if empty; otherwise 2 + ceil(N/64) | Baseline same; now 1 with direct or noninteractive sudo SSH access |
| Volumes | 1 if empty; otherwise 2 + ceil(N/64) | Baseline same; now 1 with direct or noninteractive sudo SSH access |
| Networks | 1 if empty; otherwise 2 + ceil(M/16) + ceil(N/48) | Baseline same; now 1 + ceil(M/16) with direct or noninteractive sudo SSH access |
| Compose | 1 successful list; +1 version on list failure | Same |

On **This PC**, the same CLI counts apply with zero SSH invocations. Connecting
or refreshing adds two local Docker discovery calls, plus a Windows registry
check. The baseline used two SSH calls for discovery, plus one on sudo fallback. The combined discovery now uses one SSH call, plus one on sudo fallback.
Reopening an already loaded tab can reuse its inventory if its revision has
not advanced. Unix multiplexing reuses the connection but does not eliminate
the per-command SSH channel and remote process.

## Timing baseline

| Operation | Before | After |
| --- | --- | --- |
| Cold and warm SSH | Not measured | Not measured |
| Individual inventory commands | Not measured | Not measured |
| Batched inventory commands | Not measured | Not measured |

The SSH baseline is unmeasured. OpenSSH rejected the first connection because
its ED25519 host key was absent from the local known-hosts file. No Docker
benchmark command ran. The harness takes its target from `DOCKER_BENCH_HOST`
at runtime.

No built tests or desktop measurements ran. Both requested offline
`cargo check --tests` commands passed at baseline on this host. Existing
desktop verification is tracked in [VERIFICATION.md](VERIFICATION.md).
