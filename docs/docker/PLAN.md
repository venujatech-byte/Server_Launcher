# Docker implementation plan

Docker is added incrementally to both `server_launcher_rust` (Linux) and
`server_launcher_windows` (Windows). Each milestone ships only its working
controls. The page's view registry contains only completed views; the Dockerize
entry stays hidden until S28f. The active machine and engine target are explicit
for every operation. Operations use the selected engine, never the CLI's implicit
context, and mutation jobs retain target attribution and bounded redacted output.

UI references are the SVGs in `docs/Docker/`: containers (docker-1), images
(docker-2), builds (docker-3), Dockerize (docker-4), Compose (docker-5), volumes
(docker-6), networks (docker-7), and jobs (docker-8). Their sample data is not
product data.

## GUI action to operation and verification map

| Milestone | GUI surface and action | Engine operation or behavior | Verification |
| --- | --- | --- | --- |
| S0 | Planning only | None | Review scope, command map, and acceptance matrix |
| S1 | No UI | Typed explicit-target argv builder; scrub inherited Docker target/config variables; parse JSON Lines, inspect JSON, and human-formatted sizes/percentages | Unit tests for quoting, argv, scrubbed environment, bounded output, and parser edge cases |
| S2 | Local target status | Discover CLI, daemon, permissions, versions, OS/architecture, root mode, Buildx and Compose | Classification tests; inspect CLI/daemon outcomes on local Linux engine |
| S3 | Saved SSH target | Use saved host, port, key/agent and verified host-key policy to address remote Docker over SSH | Fake-runner transport contract tests and disposable SSH/Docker fixture |
| S4 | Windows local target status | Discover Docker Desktop contexts and verify Linux `OSType`; explain unsupported Windows-container / Windows Server cases | Context and `OSType` fixtures; Windows Docker Desktop run |
| S5 | Mutation job feedback | Per-engine serialized jobs, stream cancellation, timeout, output bounds/redaction, explicit terminal states | Job transition, target ownership, redaction, timeout and queue tests |
| S6 | Docker page header, target selector, refresh, implemented-view strip, loading/error/unavailable/blocked states | Read selected target status; refresh does not mutate | Both-edition UI launch and target/state interaction |
| S7 | Live/stale status on implemented resource views | Filtered `docker events --format '{{json .}}'`, resume from last event time and refresh inventory on reconnect | Event parser, resume/reconnect tests and disposable engine event stream |
| S8 | Containers: search, state filters, inventory, selection, Overview, public-port indication | `docker ps -a --format '{{json .}}'`; `docker inspect` selected container | Fixture parser/inspect tests and real inventory screenshot |
| S9 | Container start, stop, restart, pause, unpause, rename, remove | Explicit-target `docker container` lifecycle commands; state/dependency-aware confirmation; no force or volume deletion by default | State gating and command tests; disposable container lifecycle |
| S10 | Container logs: recent, follow, copy | `docker logs` with bounded output and cancellable follow | Output-limit/follow tests; disposable log capture |
| S11 | Selected container Stats tab while visible | On-demand `docker stats --no-stream --format json`; stop on hide, target switch, or disconnect | Typed stats parsing and sample lifecycle tests; real selected-container sample |
| S12 | Selected running container Exec terminal | `docker exec -it` through existing PTY mechanism | Target/terminal contract tests and disposable container session |
| S13 | Create container form | `docker create`/`run` with validated image, loopback-default ports, environment, read-only mounts, limits, and restart policy | Form validation/argv tests; disposable create and verify; no privileged or host-network mode |
| S14 | SSH container loopback port preview | App-owned local tunnel to SSH engine's loopback binding | Tunnel ownership/cleanup tests and SSH fixture preview |
| S15 | Images inventory and selected Overview/Layers/History | `docker images --format '{{json .}}'`, `docker inspect`, history | Parser/usage tests and real image screenshot |
| S16 | Pull, tag, remove; dependency warning and remove-tag-only alternative | `docker pull`, `docker tag`, `docker image rm` | Safe-removal/dependency tests and namespaced disposable image operations |
| S17 | Push and registry login | `docker push`; credential helper or secure stdin, never logged | Redaction/credential-flow tests and private disposable registry |
| S18 | Image archive import/export | `docker image save`/`load`; safe file creation and verified local-to-SSH transfer | Existing-file protection and transfer tests; archive round trip |
| S19 | Create Container from Image | Reuse S13 form with selected image prefilled | Image-to-create handoff test and disposable container |
| S20 | Builds history, Dockerfile/Context/Build log, build options | `docker buildx build` with explicit context, Dockerfile, tag, rawjson progress, metadata/iid files, `--load`; optional check/pull/no-cache | Progress/fallback, outcome, flags and target-image verification tests; real disposable build |
| S21 | Local context upload manifest review | Exclude secrets, keys, `.git`, dependencies and generated output; reject traversal/symlinks; stage and clean only job-owned remote paths | Manifest/exclusion/symlink tests and local-to-SSH disposable build |
| S22 | Compose open/create, review and validate | `docker compose config` with explicit files, project directory and name; redacted `--no-interpolate` review; quiet validation | Model/redaction/summary tests; validation never deploys |
| S23 | Compose build, pull, up, stop, restart, down and logs | Explicit-target `docker compose` operations; down preserves volumes/orphans | Collision, command and preserve-data tests; disposable project lifecycle |
| S24 | Volumes list, inspect, create, remove | `docker volume ls --format '{{json .}}'`, inspect/create/rm; block attached volumes | Parser/attachment tests; disposable volume create/remove and blocked removal |
| S25 | Networks list, inspect, create, remove, connect, disconnect | `docker network ls --format '{{json .}}'` and network operations; protect system networks | Parser/system-network/attachment tests; disposable network operations |
| S26 | Jobs view, bounded output and cancel/reconcile | Show target, time, progress and redacted output; unknown after uncertain disconnect; read-only reconcile, no retry | State/reconnect/target/redaction tests and interrupted disposable job |
| S27 | Per-engine disk usage and safe maintenance | `docker system df`; exact selected-resource cleanup or explicitly scoped prune; volumes excluded by default | Scope/confirmation tests and disposable resource cleanup |
| S28a | No UI | Read project metadata and lock/config files as data; never execute project code | Locked/unlocked/conflicting-lock/unsupported fixtures |
| S28b | No UI | Generate reviewed production static, development, `.dockerignore`, optional Compose templates | Template tests for manager/version/output and unsupported-project cases |
| S28c | No UI | Exclusive-create new files; review and explicitly approve edits to existing files; safe replacement or job-scoped temporary recipe | File-write behavior and collision/symlink tests |
| S28d | Dockerize review panel | Display detected facts and separate source path from target engine; review Dockerfile/build steps; no build on save | Both-edition layout, keyboard and form interaction checks against docker-4 SVG |
| S28e | Build Image and image hand-off | Route reviewed context through S20/S21; show verified image ID and View/Create/Tag/Push actions | Handoff tests; Dockerize build does not run the app; owning server console progress only |
| S28f | Servers Dockerize button beside Folder | Prefill source machine and saved working directory; preserve existing Start behavior | Both-edition Servers regression and entry-flow click-through |
| S29 | Support and troubleshooting documentation | Document engines, editions, permissions, targeting, production/development and recovery | Review docs against implemented capability gates and checks |
| S30 | End-to-end acceptance | Exercise workflows across available local, SSH and Windows engines | Opt-in disposable harness and both-edition UI click-through with screenshots |

## Safety and UI invariants

- Docker commands always name the approved target and scrub inherited `DOCKER_HOST`,
  `DOCKER_CONTEXT`, TLS, certificate, and config overrides unless the profile
  intentionally supplies them. No `docker context use`.
- Never infer numeric safety decisions from rounded display strings. Keep raw
  values and display `unavailable` when parsing fails.
- Logs, job output, Compose interpolation/environment output, and credentials are
  bounded and redacted. A disconnected mutation becomes unknown until reconciled;
  it is never automatically retried.
- Published ports default to loopback. Public bindings carry an amber explanation;
  firewall messaging does not imply host-firewall protection.
- Destructive actions identify the resource and target, show dependencies, and
  preserve volumes/orphans by default. No blanket cleanup, privileged containers,
  host networking, daemon controls, Swarm, multi-platform builds, builder
  management, volume backup/restore, or durable remote jobs.
- Resource views include loading, empty, stale, error, and permission-denied
  states. Visible controls invoke a typed operation or state why they are disabled.
- No mock resources are presented as live engine data. SVG sample data is visual
  reference only.
