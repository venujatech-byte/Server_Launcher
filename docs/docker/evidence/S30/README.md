# S30 verification record

The native test targets were first checked at `61a4af6` on Linux x86-64.
The Linux and Windows GNU test targets also compiled at `a091818`.
Follow-up runs exercised disposable local and SSH engines. The native
desktop workflow results remain open.

| Check | Result | Evidence |
| --- | --- | --- |
| Linux native edition | Passed compilation | `cargo check --tests --manifest-path server_launcher_rust/Cargo.toml` |
| Windows native edition | Passed cross-compilation | `cargo check --tests --target x86_64-pc-windows-gnu --manifest-path server_launcher_windows/Cargo.toml`. The check reported 18 existing warnings. |
| Locked Vite fixture | Passed on the host | Node 24.23.0, npm 9.2.0, Vite 7.3.8. Generated npm lockfile v3, ran `npm ci` and the production build, checked `dist/index.html`, and fetched the fixture page from the development server on loopback. The lockfile remained byte-identical after install and build. |
| SSH recipe staging | Passed over loopback SSH | A temporary sshd used a custom high port, dedicated Ed25519 key, and strict host-key checking. The launcher staging script handled a project path with spaces and an apostrophe, kept the existing project Dockerfile and ignore file, applied the exclusions, and removed its temporary stage. |
| Engine smoke test preflight | Passed local validation | Verified Bash command syntax, opt-in argument handling, explicit SSH quoting, and generated build-context archive contents. It stopped at Docker discovery before any engine mutations. |
| Installed local engine | Passed | Ubuntu Docker Engine 29.1.3, Buildx 0.30.1, and Compose 2.40.3. `hello-world` pulled and ran on the installed rootful daemon. |
| Vite images in Docker | Passed on the local engine | Used temporary archive contexts with recipes matching the production and development templates. Verified the loaded image IDs, confirmed that builds created no containers, started the images separately, and exercised Nginx SPA fallback and Vite HTTP on loopback. Existing project files and the lockfile stayed byte-identical. |
| Two-engine smoke test | Passed | Fixture `slcheck-9f58c167cfbe`. Separate disposable rootful daemons, one reached through SSH with a dedicated key and custom port. Build, lifecycle, logs, stats, exec, attachment guards, engine isolation, Compose volume preservation, image archive transfer and loopback registry push/pull passed. The harness exited 0 after using pinned sockets and safely handling an already-removed fixture tag during cleanup. |
| Fixture cleanup | Passed | Both temporary engines, test contexts and the loopback registry were removed. The installed Docker service remains enabled and active with zero containers. `docker system df` returned JSON rows for images, containers, volumes and build cache. The current non-root login still needs `sudo` for the installed engine socket. |
| Rootless engine | Passed core CLI and registry workflows | Ubuntu 24.04's packaged RootlessKit, uidmap and slirp4netns ran Docker Engine 29.1.3 under the existing AppArmor policy. A private CLI home selected the isolated Unix-socket context and `docker info` reported `name=rootless`. Buildx loaded an image, loopback HTTP served its page, and container exec, logs, stats, volume blocking on a stopped container, and cleanup passed. A disposable TLS registry inside the rootless network namespace rejected an untrusted CA and an invalid password. With the fixture CA in the daemon's private certificate directory, login via stdin, push and pull passed, and the image ID after pulling matched the original. The rootless launcher click-through remains pending. |
| Linux native desktop click-through | Pending | CI packages are available at `0008f3b`. Later fixes need a package built from the revision under test. |
| Windows Docker Desktop click-through | Pending | No native Windows session or Docker Desktop engine was available. |
| Screenshots | Pending | The CLI and container checks ran without the launcher interface. |

The repository's Rust test targets were type-checked. Running those tests
and completing the checks above require the corresponding test environments.
Use the [fixture harness and click-through](../../VERIFICATION.md) for the
remaining live runs.

## Follow-up verification

| Change | Verification |
| --- | --- |
| SSH permission screen layout (`9ce34ce`) | Linux and Windows GNU `cargo check --tests` passed. The regression test checks the painted Refresh and permission message positions in a 1301 × 646 workspace. Desktop confirmation is pending. |
| Compose port review (`ea8851c`) | Compose 2.40.3 emitted the expected JSON for a published range, two omitted host ports, and an explicit zero port on IPv6 loopback. The Rust review regression fixtures compiled on Linux and Windows GNU. |
| Compose variable-based ports | Compose 2.40.3 returned an unresolved string for the short port syntax and accepted the fixture with `config --quiet`. The launcher now preserves a warning for that mapping without displaying variable names or values. This Compose version rejected an unresolved `host_ip` in long syntax during non-interpolated review. The UI continues to report a config review error for that case. |
| Dockerize SSH metadata sizing (`06149f5`) | The metadata shell script returned 11,184,864 bytes for an 8 MiB npm lockfile, within the new encoded capture budget. A lockfile one byte larger was refused. Linux and Windows GNU `cargo check --tests` passed. The full launcher SSH round trip for this input is pending. |
| Build cache cleanup (`43fe3ea`) | On two fresh disposable rootful Docker 29.1.3 sockets, Buildx 0.30.1 reported distinct cache IDs. With a conflicting `BUILDX_BUILDER` value, `buildx prune --builder default --filter until=24h --force` kept both caches. A second CLI-only fixture used `until=1s` and removed four eligible cache records from the selected socket. Both runs preserved the other engine's cache and both engines' fixture images, containers, and named volumes. The launcher confirmation dialog still needs a desktop check. |
| SSH preview transport | A disposable loopback SSH server with strict key checking emitted both OpenSSH readiness markers and forwarded an HTTP response through two distinct loopback listeners. Terminating the first SSH client closed its listener while the second continued to serve. Container binding reconciliation and browser launch still need the desktop check. |
| Docker SSH standard input (`844fefc`) | A disposable SSH client config with `RequestTTY force` allocated a terminal by default. With explicit `-T`, the remote command returned the exact SHA-256 of a test stdin payload without echoing it. Separate HTTP and TLS fixtures accepted valid `docker login --password-stdin` credentials and rejected invalid ones. The TLS fixture also rejected the untrusted CA before it was installed in the isolated rootless config. The command pinned the rootless socket resolved over SSH, and the image ID matched after push and pull. The launcher login dialog remains a desktop check. |
| SSH build upload | The launcher staging script accepted a verified tar over disposable SSH, preserved a path containing spaces, rejected an archive with one extra byte, and removed both job directories. The Rust fixture for matching the effective ignore rules to the archived copy compiled. The launcher upload review and edit-after-review check remain pending. |
| Compose project identity | With Docker Compose 2.40.3 on a disposable engine, two folders sharing a project name returned the same full container ID from `compose ps`. Docker inspect identified only the creating folder and config file. The launcher now checks these labels before showing Services status or rechecking an interrupted Compose job. The desktop collision check remains pending. |
| Stopped-container networking | Docker Engine 29.1.3 with an independent containerd accepted both connect and disconnect on created and exited containers. A configured attachment persisted when the container started. Linux and Windows GNU `cargo check --tests` passed. The desktop confirmation still needs a manual check. |
| Isolated two-engine rerun | Fixture `slcheck-3a8b73c30910` passed the full CLI harness with an independent containerd for each daemon and a registry on the disposable local engine. The run verified lifecycle, logs, stats, exec, attachment blocking, engine isolation, Compose volume preservation, archive transfer and registry push/pull. Audit of the installed engine found two scratch image tags from earlier follow-up fixtures, `sl-compose:fixture` and `sl-maintenance:seed`. Their fixture markers were verified and only those tags were removed. The rerun left no fixture tags on the installed engine. |
| Build runner CLI flags | Buildx 0.30.1 ran both `rawjson` and `plain` on a disposable engine with an independent runtime. The config digest from `--metadata-file` matched the exact image ID after `--load`. A separate `--check` loaded no image. The fixture produced no containers or image tags on the installed engine. The launcher progress and output-limit status still need desktop verification. |
| Dockerize SSH project save | The review and write scripts ran over a disposable SSH connection with a quoted project path. Exclusive creation, replacement with the reviewed mode, stale review and alternate-file rejection, symlink rejection, and cleanup passed. The desktop diff, approval, and save controls still need the manual check. |
| Dockerize SSH temporary build | The launcher recipe staging script built from a quoted project path over strict-key SSH on a disposable engine. The exported image contained only the expected fixture file. The Dockerfile-specific ignore rules and the generated exclusions removed the test `.env.local`, key, and generated output from the context. Buildx omitted the config digest in metadata for this fixture, and the launcher-style fallback to `iidfile` matched the inspected image ID. Building created no container, preserved the original project files, and removed the staging directory. The image tag was absent on the other engine. |
| Events resume and output limit | A disposable rootless Docker 29.1.3 engine resumed the CLI event stream from the launcher-style nanosecond cursor. It emitted an 80 KiB container event followed by a network event. The launcher reader regression test for oversized records compiled on Linux and Windows GNU. A desktop reconnect remains to be checked. |
| SSH image archives | The launcher export and checksum-verification commands ran over a disposable SSH connection to rootless Docker 29.1.3. An altered copy was rejected before it could recreate the test tag. The verified copy restored the same image ID. Both attempts cleaned up their private staging directory. The no-overwrite export and FIFO import regression tests compiled. |
| Interactive container Exec | The pinned `docker container exec -it -- <id> /bin/sh` command ran in a local PTY and through a strict-key SSH PTY on a disposable rootless engine. Both runs confirmed interactive input and output, a resize from 24 × 80 to 35 × 110, and exit status propagation. Launching each edition's external terminal remains a desktop check. |
| Buildx capability gating | With a broken Buildx plugin in an isolated CLI home, Docker returned top-level help with exit code 0. The installed plugin returned the specific build usage, advertised `--check`, and listed `rawjson` progress. The launcher now distinguishes these responses before enabling actions. The desktop disabled-state check remains pending. |
| Dockerize Buildx preflight (`e43a3cb`) | Linux and Windows GNU `cargo check --tests` passed. The desktop check for missing Buildx should confirm that preview stops before context preparation and that Dockerfile review and save still work. |
| Repeatable Dockerfile check | Fixture `slcheck-f0c0a000cd21` passed the updated CLI harness on two disposable rootful engines with independent runtimes. Buildx 0.30.1 checked the Dockerfile locally and over SSH without loading the fixture tag. The subsequent builds, archive transfer, Compose lifecycle, and registry round trip passed. |

## Branch handoff

The implementation is on `feat/docker-management`.
It includes engine selection and events, container lifecycle and inspection,
logs, stats, Exec and SSH preview, image and registry operations, archives,
Buildx and reviewed uploads, Compose, volumes, networks, Jobs, maintenance,
and production and development Dockerize workflows for local and SSH projects.

GitHub Actions compiled and packaged Linux and Windows and prepared the
release bundle at `0008f3b`, which includes SSH Dockerize saves and the SSH
permission-screen layout fix. The run page has the native x86-64 packages
for those checks. Linux and Windows GNU test targets compiled at `e43a3cb`.
The latest packaging run is still at `0008f3b`. A dispatch from this workspace
returned HTTP 403.
[GitHub Actions run and download artifacts](https://github.com/venujatech-byte/Server_Launcher/actions/runs/48051900573)

Use the [desktop checklist](../../VERIFICATION.md) for the native Linux and
Windows Docker Desktop click-through. Put screenshots from those runs under
`docs/docker/evidence/S30/`. The [original SVG layout references](../../../Docker/)
remain available for comparison. The CLI results above are recorded separately
from the desktop checks.

<details>
<summary>Ordered implementation history through e43a3cb</summary>

```text
1f21487 docs(docker): add implementation plan and acceptance matrix
fa74501 feat(docker): add typed command builder and output parsers
f7f0c9f feat(docker): add local engine discovery and capability detection
ce77a18 fix(docker): reject nonlocal contexts for This PC
430076a feat(docker): add SSH engine transport
968b00d feat(docker): add Docker Desktop context handling
059a98d fix(docker): bound local discovery reads and add a deadline
a5ff08e feat(docker): add job runner with redaction and per-engine queue
f867a62 feat(docker): add Docker page shell and target selector
13c22aa feat(docker): add live event stream and stale handling
b693603 feat(docker): add container inventory and overview
35f3463 fix(docker): pin local operations to the validated socket
1b188c0 feat(docker): add container lifecycle actions
70dbf24 feat(docker): add container logs
e78e341 feat(docker): add on-demand container stats
3bd369b feat(docker): add container exec terminal
cd95f75 feat(docker): add create container form
effd581 feat(docker): add SSH tunnel preview for published ports
f961e02 feat(docker): add image inventory and inspect
ef091d1 feat(docker): add image pull, tag and safe removal
7bff8f1 feat(docker): add image push and registry login
f85cc2a feat(docker): add image archive import and export
1351c58 feat(docker): add create container from image
4b8e2c2 feat(docker): add build runner and build history
907d7a0 feat(docker): add local-to-SSH build context transfer
3cc9f49 feat(docker): add Compose projects and config review
4a4b066 feat(docker): add Compose lifecycle actions
c906317 feat(docker): add volume management
9c62dae feat(docker): add network management
e91e060 feat(docker): add jobs view with reconciliation
a955eb7 feat(docker): add disk usage and safe maintenance
548ad74 feat(dockerize): add project metadata detection
2c3856c feat(dockerize): add Dockerfile and ignore-file templates
476bd95 feat(dockerize): add safe Docker file writing
cd44c82 feat(dockerize): add review panel
3340ce0 feat(dockerize): wire builds and image hand-off
044c8a6 feat(dockerize): add Dockerize entry beside Folder
61a4af6 docs(docker): add support matrix and troubleshooting
7dea6a6 test(docker): verify desktop workflows end to end
3d5ebc1 fix(docker): pin smoke tests to engine sockets
dfb5fe1 fix(docker): match workspace layout to launcher theme
88fc4be fix(docker): keep header actions in the top row
c25ed53 fix(docker): distinguish public bindings and TCP previews
9d04d7d fix(docker): show container health and mounts
9ce34ce fix(docker): top-align engine header actions
ea8851c fix(docker): show Compose port ranges in review
06149f5 fix(dockerize): fit SSH capture to metadata limits
039b5c6 docs(docker): record follow-up verification
ccd3c16 fix(dockerize): recheck alternate files before saving
3ed5a94 fix(dockerize): preserve build target in Dockerfile handoff
a4b0d88 fix(docker): track dispatch for all engine jobs
2ed9010 fix(docker): use exact network identity for reconciliation
43fe3ea fix(docker): check filtered cleanup support before review
10ea886 docs(docker): verify prune isolation across engines
b8342dc fix(docker): stop log streams when engine disconnects
8bef668 fix(docker): close previews when port bindings disappear
b7c1ff5 docs(docker): cover local and SSH lifecycle checks
844fefc fix(docker): disable SSH TTY for non-interactive commands
8587c53 docs(docker): record SSH registry login verification
041e3fb fix(docker): keep reviewed upload ignore rules consistent
6bf1cbd fix(docker): verify Compose identity before showing status
295fce9 fix(docker): allow network changes on stopped containers
affbfda fix(docker): report plain build progress and uncertain outcomes
993abba docs(docker): record rootless engine verification
5c6e3c4 docs(docker): verify rootless TLS registry round trip
a091818 feat(dockerize): review and save files on SSH projects
0008f3b docs(docker): record SSH TLS verification and handoff
6c7b7ce fix(docker): keep events live after oversized records
467c89e fix(docker): recheck container lifecycle actions before dispatch
176a6b4 fix(docker): keep archive import from blocking on special files
c63c9e3 docs(docker): verify interactive container Exec locally and over SSH
9ee5a19 fix(docker): normalize Windows Dockerfile paths before upload
11e02c4 fix(docker): gate build actions on Buildx capabilities
e43a3cb fix(dockerize): verify Buildx before preparing a context
```

</details>
