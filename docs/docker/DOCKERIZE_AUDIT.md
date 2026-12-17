# Dockerize from Servers

Both editions define the same 42 Add Server templates in `src/modals.rs`. This audit covers the saved command, project scan, generated files and handoff to Buildx. Detection must never execute a project, copy a stored shell command into an image, or import server environment values. Builds can execute project code and require a separate user action.

| Finding | Evidence | Severity | Change needed | Status |
| --- | --- | --- | --- | --- |
| D1. Server identity is lost | Both editions, server_detail.rs and app.rs, ProjectReview::new and SshProject::new | High | Carry a recognized launch profile and port from local and SSH entries. Discard hints on folder or source changes. | Implemented, regression passed on Linux |
| D2. Detection assumes npm and Vite | dockerize/backend.rs detect and backend/remote.rs detect_remote | High | Read bounded project manifests as data on both machines, with matching pre-build checks. | Bounded manifest scan implemented, routing added |
| D3. Generation only supports Vite | dockerize/templates.rs generate and review/recipe.rs recipe | High | Generate reviewed per-runtime Dockerfiles, ignores and optional Compose mappings. Keep state and credentials outside images. | Connected to the reviewed Buildx path, compiled only |
| D4. Review assumes Node, npm and a static web server | review/form/setup.rs detected_setup and review/form.rs mode_tabs | Medium | Present actual runtime, start command, prerequisites and container port. | Runtime-specific forms and automatic detection implemented, compiled only |
| D5. Multi-service launchers cannot be represented by one application image | modals.rs Supabase and Docker Compose presets | High | Hand off to Compose on the source machine, with explicit configuration review. | Source-bound editor handoff implemented, regression passed on Linux. Supabase requires self-hosted Compose files. |
| D6. No regression checks cover the entire menu | dockerize/tests.rs and templates/tests.rs | High | Enumerate the real presets and exercise generation or stack routing in both editions. | Catalog regression passed on Linux |
| D7. Service builds still scan arbitrary project folders | review/form.rs detect and review/build.rs prepare_build | High | Generate an isolated two-file context for local and SSH services even without a working directory. | Implemented, regression passed on Linux |
| D8. Packaged services could overwrite shared build exclusions | review/files.rs prepare_save and remote_files.rs prepare_script | High | Scope the service exclusion to Dockerfile.dockerignore on both machines. | Implemented, regression compiled only |
| D9. Custom launchers have no generated recipe | review/form.rs mode_tabs and services.rs generate | Medium | Offer an explicit base image and reviewed exec arguments for projects whose dependencies are already installed in the image. | Implemented, regression passed on Linux |
| D10. Standalone Node scripts attempted npm installs without a manifest | services/applications.rs profile and Launch::new | Medium | Separate bare Node entry points from npm and recognize common fixed Flask and Uvicorn commands. | Implemented, regression passed on Linux |
| D11. Fixed language versions could conflict with project manifests | review/form/setup.rs detected_setup and services.rs generate | Medium | Allow reviewed source image overrides without losing the install steps. Keep packaged service images fixed. | Implemented, regression compiled only |
| D12. Poetry projects with project metadata could bypass the lockfile or miss Uvicorn | services/applications.rs python_setup | High | Prefer Poetry when no requirements file takes precedence. Use the project virtual environment and add Uvicorn if undeclared for FastAPI. | Implemented, regression passed on Linux |
| D13. Saving generated files invalidates the next build | review/build.rs prepare_build and review/files.rs | High | Track confirmed source saves, exclude local exports of SSH projects and discard old plans before editing files. | Implemented, Rust regression passed on Linux |
| D14. Changes to npm dependencies could pass review unnoticed | backend.rs detect | High | Fingerprint every manifest read, including package.json, npm locks and Vite configuration on local and SSH sources. | Implemented, Rust regression passed on Linux |
| D15. npm lifecycle scripts cannot read project files | templates.rs node_setup | High | Copy source before installation for projects with install hooks or local dependencies. Keep the dependency cache layer for other projects. | Local postinstall fixture failed before and passed after. Rust regression passed on Linux |
| D16. Ignore rules can exclude npm inputs after detection | review/build.rs prepare_build | Medium | Check the local snapshot for the root package manifest and selected lockfile before a local build or SSH upload. Preserve exclusions. | Implemented, regression passed on Linux |
| D17. A preset can select an absent npm script | services.rs Profile::generate | High | Validate startup scripts against nonempty package.json entries and allow the npm start server.js fallback. | Implemented, regression passed on Linux |
| D18. Queued SSH builds can use changed project inputs | builds/runner.rs remote | High | Recheck the exact source directory and detected metadata before launching Buildx. Files can still change during the build. | Implemented, regression compiled only |
| D19. Non-npm dependency locks were checked only for presence | backend/manifests.rs scan and backend/remote.rs detect_remote | High | Hash bounded lock contents for both source types before accepting a build. | Regression passed on Linux |
| D20. uv.lock was ignored when installing Python dependencies | services/applications.rs python_setup | High | Use [locked uv sync](https://docs.astral.sh/uv/guides/integration/docker/) with the selected Python image and verify the Uvicorn entry point for FastAPI. | Regression passed on Linux |
| D21. An interrupted handoff can open a stale dialog | page/mod.rs queue_image_handoff, queue_existing_build and stop_events | Medium | Keep only the newest request, cancel it on departure and recheck the engine without losing the previous inventory identity. | Regression compiled only |
| D22. Dockerize can show a failed build with no diagnostic | review/build.rs show_result | High | Display the existing redacted Buildx log and expand it for failed or unconfirmed jobs. | Regression passed on Linux |
| D23. Common credential files entered directory-based Vite images | templates.rs finish and services.rs generate | High | Share templates/application.dockerignore across applications. Packaged services retain their empty context. | Local Buildx directory fixture copied seven dummy sensitive files before and zero after. No live SSH run. |
| D24. Saving generated ignore files could remove project-specific exclusions | files.rs and remote_files.rs prepare | High | Preserve existing rules, append generated exclusions once and enforce the build size limit before approval. | Regression passed on Linux |
| D25. Retry can upload stale project files | review/preview.rs show_preview and review/summary.rs footer | High | Consume the plan at submission and regenerate snapshots on explicit preview. | Regression passed on Linux |
| D26. Jobs Rebuild can substitute an unrelated Dockerfile for a temporary recipe | builds/mod.rs rebuild_spec | High | Restrict disk recipe replay to disk builds and explain how to retry through Servers. | Regression compiled only |
| D27. Public port selection follows a changed project or machine | review/form.rs project_folder and review/mod.rs invalidate_for_host_change | High | Restore loopback when the directory, source, target or saved host binding changes. | Regression passed on Linux |
| D28. Node preset can point at a missing root script | services.rs Profile::generate | High | Validate reviewed server.js and index.js against detected files. Allow source-dependent installs that may generate files. | Regression passed on Linux |
| D29. Ignoring poetry.lock allows dependency resolution without the reviewed lock | services/applications.rs python_setup | High | Require both Poetry inputs inside the image before installing on either engine. | Regression passed on Linux |
| D30. An ignored or ungenerated Node entry file fails only at startup | services.rs Profile::generate | High | Check the selected root script after copying files and running install hooks. | Local npm fixture rejected ignored index.js and accepted included index.js using the extracted guard. Rust regression passed on Linux |
| D31. Missing SPA index can expose the Nginx welcome page | templates.rs generate | High | Require a nonempty index.html in the reviewed SPA output before the Nginx stage. | Extracted check rejected missing and empty files and accepted nonempty output in a disposable Node builder. Rust regression passed on Linux |
| D32. Standalone template checks miss the saved-server path to the upload snapshot | review/tests.rs saved_vite_server_produces_a_filtered_upload_without_editing_the_project | Medium | Exercise local detection, the saved port and mode, Compose mapping, private file filtering and preservation of existing files in one fixture. | Regression passed on Linux |
| D33. An npm lock can override an unsupported packageManager | backend.rs detect | High | Infer the manager from a lock only when the declaration is absent. | Regression passed on Linux |
| D34. Review retains raw npm commands and displays build script contents on hover | backend.rs detect and review/form/setup.rs detected_setup | High | Keep script names and the metadata digest. Inspect SSR flags during parsing only. Project files still need to be free of credentials. | Regression passed on Linux |
| D35. Edited startup arguments can embed credentials in CMD | services.rs generate and templates.rs generate | High | Reject common inline secret flags, assignments and URLs with passwords before producing a Dockerfile. Arbitrary secrets cannot be detected reliably. | Regression passed on Linux |
| D36. Script names and secret file paths can trigger credential rejection | templates.rs startup_json | Medium | Check flags, assignments, command strings and URLs while allowing plain script names and paths. | Regression passed on Linux |
| D37. Image inspection errors after Buildx success disable rechecking | builds/runner.rs verify_image and jobs/worker.rs Pending::run | High | Keep the dispatched result Unknown when inspection is unavailable. Retain failure for a confirmed ID mismatch. | Regression passed on Linux |
| D38. Older image inventory can consume the built image selection | images/mod.rs Images::focus | Medium | Cancel pending inventory and clear old details before resolving the built image on a fresh read. | Regression passed on Linux |
| D39. View Image can focus the wrong tag for an implicit latest or Docker Hub shorthand | images/mod.rs Images::render | Medium | Compare normalized registry, repository and tag among rows with the verified image ID. | Regression passed on Linux |
| D40. Python projects default to 3.12 even when excluded by requires-python | services/applications.rs profile | High | Select a matching 3.10–3.14 slim image for simple whole-minor bounds. Ask for an explicit image for patch pins or unsupported syntax. | Range and override regression passed on Linux. Python container startup unverified. |
| D41. Legacy Poetry projects lose their name and Python constraint | backend/manifests.rs scan | High | Read tool.poetry metadata as a fallback for missing project fields and translate Python 3 caret ranges. | Linux regression passed. Container startup unverified. |
| D42. Unlocked Poetry projects can omit runtime dependencies | services/applications.rs python_setup | High | Install the main Poetry dependency group when declared. Preserve the lock check for locked projects and requirements.txt precedence. | Linux regression passed. Container startup unverified. |
| D43. Failed npm downloads can be mistaken for SSH disconnects | builds/runner.rs Request::run and builds/progress.rs npm_network_hint | Medium | Explain npm DNS and timeout codes on failed generated builds with no existing diagnostic. Preserve SSH errors and avoid guessing from a silent npm ci. | Code present; runtime not verified |
| D44. Unrecognized npm scripts had no guided build path | services.rs resolve and Profile::generate | Medium | Reuse the npm install recipe for supported single-package projects. Require an explicit startup command; never copy a saved host command. | Regression added |
| D45. Poetry could declare Uvicorn without installing its entry point | services/applications.rs python_setup | High | Use the project virtual environment explicitly and verify Uvicorn is installed there for FastAPI. | Regression updated; runtime unverified |
| D46. The .NET recipe published unused output then built again at startup | services/applications.rs profile | Medium | Build once and start with `dotnet run --no-build`. | Regression added; runtime unverified |
| D47. Caddyfile detection used the packaged-service lookup | services.rs resolve | Medium | Reuse the existing Caddy application profile for detected projects. | Regression added |
| D48. npm start fallback files could be missing from the build context | services.rs Profile::generate | Medium | Check server.js after installation and COPY when package.json has no explicit start script. | Regression added |

## Add Server coverage

Both editions use the same menu. The 25 application presets and 15 packaged services have single-image routes. Two presets open Compose. The catalog test in `dockerize/services/tests.rs` enumerates the actual menu and checks recipe generation or stack routing with synthetic inputs. It does not start projects. Custom server commands are not translated automatically: use the reviewed npm or custom runtime fields, an existing Dockerfile, or the Compose editor for a multi-service stack.

| Add Server templates | Dockerize route | Check before use |
| --- | --- | --- |
| React (Vite), Vue (Vite) | Vite dev or static Nginx | Verify dev or build script and static output folder. |
| Next.js, Nuxt, SvelteKit, Astro | npm development server | Shared dev commands use package dependencies to identify the framework. |
| Angular, Storybook, NestJS, Strapi CMS | Project CLI or npm scripts | Check the script and listener. |
| Node / Express | node server.js | Without package.json only built-in modules are available. |
| React Native (Metro), React Native (Expo) | JS development server | Check device access and additional ports. No mobile binary is generated. |
| FastAPI (Uvicorn), Flask, Django | Python | Check the module name, Python version and dependencies. uv.lock selects uv before requirements.txt. Otherwise use requirements.txt, Poetry or an installable pyproject.toml. |
| Spring Boot (Maven), ASP.NET Core (dotnet watch) | Maven or .NET SDK | Use a buildable root project and compatible SDK. |
| Go (Air Live Reload), Rust (Cargo Watch) | Root Go package or default Cargo binary | No host watcher. Check listener address and port in the application. |
| Laravel (Artisan), Ruby on Rails, Phoenix (Elixir) | Composer, Bundler or Mix | Review native extensions, assets, database, endpoint and runtime keys. |
| Caddy Web Server | Caddy | Check the Caddyfile and content paths under /app. |
| Firebase Emulator Suite | Node with [Java runtime](https://firebase.google.com/docs/emulator-suite/install_and_configure) | Set emulator hosts in firebase.json and publish other ports separately. |
| PostgreSQL, MySQL, MariaDB, Redis, MongoDB | Packaged database | New storage only. Provide credentials and volumes at runtime. |
| PocketBase, MeiliSearch, Elasticsearch | [PocketBase release](https://pocketbase.io/docs/going-to-production/) or search service image | Check architecture, storage and credentials. |
| Ollama (Local AI/LLM), LiteLLM Proxy | Packaged inference server or gateway | Provide models or provider credentials. Review [LiteLLM version](https://docs.litellm.ai/release_notes/v1.106.1/v1-106-1) and [security notice](https://docs.litellm.ai/blog/security-incident-oct-21-2026) before deployment. |
| MinIO (S3 Object Storage), Mailpit (SMTP Testing), RabbitMQ | Management console | Publish the [MinIO API](https://github.com/minio/minio/blob/master/docs/orchestration/docker-compose/docker-compose.yaml), SMTP or AMQP port separately. |
| LocalStack (AWS Emulator), Azurite (Azure Emulator) | Packaged emulator | Review [LocalStack authentication](https://docs.localstack.cloud/aws/getting-started/installation/) or extra Azurite ports. No automatic host socket mount. |
| Docker Compose, Supabase (Local CLI) | Compose editor | Choose an existing stack. Supabase needs the [self-hosted files](https://supabase.com/docs/guides/self-hosting/docker). CLI config.toml alone is insufficient. |

## Verification scope

Local Linux checks on 2026-12-14 used disposable projects, Buildx, the Node 24 development Dockerfile strings extracted from templates.rs and manually prepared tar contexts. The launcher UI was not run.

The approved Linux run of `cargo test --locked --offline docker::dockerize::` passed 41 tests with 773 filtered out. It covered recipe generation or stack routing for all 42 menu entries, local snapshot filtering and simulated SSH file operations. The run covers changes through D32. A later filtered Linux run through D42 passed 52 tests, including image selection, build progress and job diagnostics. No live SSH session was used.

| Sample | Observed result |
| --- | --- |
| Dependency-free npm server | Built, matched the image ID and served HTTP on container port 5173. |
| npm postinstall reading setup.js | The old recipe failed with a missing module. The revised recipe built, ran the hook and served HTTP. |
| Vite 6.4.6 with preinstalled dependencies and existing --host and --port flags | The generated arguments selected port 4321 and HTTP returned 200 in an isolated container. |
| Vite 7 with registry downloads | Stopped at the 150-second test limit during npm ci. A separate container timed out on a DNS lookup for the npm registry. |
| Vite 7 with preloaded dependencies | A test-only cache mount and offline npm ci completed. Image ID and HTTP checks passed. |

The fixture tar had to exclude .env before upload. A hand-packed tar containing .env failed the exclusion check with the Dockerfile-specific ignore file alone. The launcher's snapshot code separately excludes .env. Live SSH, Windows runtime, other presets and application-specific secrets and storage still need runtime verification.
