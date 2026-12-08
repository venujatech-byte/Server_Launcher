# S30 verification record

The native test targets were checked at `61a4af6` on Linux x86-64. A
follow-up run installed Docker and exercised disposable local and SSH
engines. The native desktop workflow results remain open.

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
| Rootless engine | Passed core CLI workflows | Ubuntu 24.04's packaged RootlessKit, uidmap and slirp4netns ran Docker Engine 29.1.3 under the existing AppArmor policy. A private CLI home selected the isolated Unix-socket context and `docker info` reported `name=rootless`. Buildx loaded an image, loopback HTTP served its page, and container exec, logs, stats, volume blocking on a stopped container, and cleanup passed. The rootless launcher click-through and registry workflow remain pending. |
| Linux native desktop click-through | Pending | No launcher executable built from the verification commit was available. Workspace Rust verification uses `cargo check`. |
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
| Dockerize SSH metadata sizing (`06149f5`) | The metadata shell script returned 11,184,864 bytes for an 8 MiB npm lockfile, within the new encoded capture budget. A lockfile one byte larger was refused. Linux and Windows GNU `cargo check --tests` passed. The full launcher SSH round trip for this input is pending. |
| Build cache cleanup (`43fe3ea`) | On two fresh disposable rootful Docker 29.1.3 sockets, Buildx 0.30.1 reported distinct cache IDs. With a conflicting `BUILDX_BUILDER` value, `buildx prune --builder default --filter until=24h --force` kept both caches. A second CLI-only fixture used `until=1s` and removed four eligible cache records from the selected socket. Both runs preserved the other engine's cache and both engines' fixture images, containers, and named volumes. The launcher confirmation dialog still needs a desktop check. |
| SSH preview transport | A disposable loopback SSH server with strict key checking emitted both OpenSSH readiness markers and forwarded an HTTP response through two distinct loopback listeners. Terminating the first SSH client closed its listener while the second continued to serve. Container binding reconciliation and browser launch still need the desktop check. |
| Docker SSH standard input (`844fefc`) | A disposable SSH client config with `RequestTTY force` allocated a terminal by default. With explicit `-T`, the remote command returned the exact SHA-256 of a test stdin payload without echoing it. On a disposable Docker engine, the same SSH transport accepted valid `docker login --password-stdin` credentials against a loopback HTTP Basic Auth fixture and rejected invalid ones. Credentials were saved in the disposable Docker configuration. The launcher login dialog and TLS registry verification remain desktop checks. |
| SSH build upload | The launcher staging script accepted a verified tar over disposable SSH, preserved a path containing spaces, rejected an archive with one extra byte, and removed both job directories. The Rust fixture for matching the effective ignore rules to the archived copy compiled. The launcher upload review and edit-after-review check remain pending. |
| Compose project identity | With Docker Compose 2.40.3 on a disposable engine, two folders sharing a project name returned the same full container ID from `compose ps`. Docker inspect identified only the creating folder and config file. The launcher now checks these labels before showing Services status or rechecking an interrupted Compose job. The desktop collision check remains pending. |
| Stopped-container networking | Docker Engine 29.1.3 with an independent containerd accepted both connect and disconnect on created and exited containers. A configured attachment persisted when the container started. Linux and Windows GNU `cargo check --tests` passed. The desktop confirmation still needs a manual check. |
| Isolated two-engine rerun | Fixture `slcheck-3a8b73c30910` passed the full CLI harness with an independent containerd for each daemon and a registry on the disposable local engine. The run verified lifecycle, logs, stats, exec, attachment blocking, engine isolation, Compose volume preservation, archive transfer and registry push/pull. Audit of the installed engine found two scratch image tags from earlier follow-up fixtures, `sl-compose:fixture` and `sl-maintenance:seed`. Their fixture markers were verified and only those tags were removed. The rerun left no fixture tags on the installed engine. |
| Build runner CLI flags | Buildx 0.30.1 ran both `rawjson` and `plain` on a disposable engine with an independent runtime. The config digest from `--metadata-file` matched the exact image ID after `--load`. A separate `--check` loaded no image. The fixture produced no containers or image tags on the installed engine. The launcher progress and output-limit status still need desktop verification. |
