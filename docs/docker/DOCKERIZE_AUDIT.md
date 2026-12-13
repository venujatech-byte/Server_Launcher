# Dockerize from Servers

Both editions define the same 42 Add Server templates in `src/modals.rs`. This audit covers the saved command, project scan, generated files and handoff to Buildx. Detection must never execute a project, copy a stored shell command into an image, or import server environment values. Builds can execute project code and require a separate user action.

| Finding | Evidence | Severity | Change needed | Status |
| --- | --- | --- | --- | --- |
| D1. Server identity is lost | Both editions, server_detail.rs and app.rs, ProjectReview::new and SshProject::new | High | Carry a recognized launch profile and port from local and SSH entries. Discard hints on folder or source changes. | Implemented, regression compiled only |
| D2. Detection assumes npm and Vite | dockerize/backend.rs detect and backend/remote.rs detect_remote | High | Read bounded project manifests as data on both machines, with matching pre-build checks. | Bounded manifest scan implemented, routing added |
| D3. Generation only supports Vite | dockerize/templates.rs generate and review/recipe.rs recipe | High | Generate reviewed per-runtime Dockerfiles, ignores and optional Compose mappings. Keep state and credentials outside images. | Connected to the reviewed Buildx path, compiled only |
| D4. Review assumes Node, npm and a static web server | review/form/setup.rs detected_setup and review/form.rs mode_tabs | Medium | Present actual runtime, start command, prerequisites and container port. | Runtime-specific forms and automatic detection implemented, compiled only |
| D5. Multi-service launchers cannot be represented by one application image | modals.rs Supabase and Docker Compose presets | High | Hand off to Compose on the source machine, with explicit configuration review. | Source-bound editor handoff implemented, regression compiled only. Supabase requires self-hosted Compose files. |
| D6. No regression checks cover the entire menu | dockerize/tests.rs and templates/tests.rs | High | Enumerate the real presets and exercise generation or stack routing in both editions. | Catalog regression compiled only |
| D7. Service builds still scan arbitrary project folders | review/form.rs detect and review/build.rs prepare_build | High | Generate an isolated two-file context for local and SSH services even without a working directory. | Implemented, regression compiled only |
| D8. Packaged services could overwrite shared build exclusions | review/files.rs prepare_save and remote_files.rs prepare_script | High | Scope the service exclusion to Dockerfile.dockerignore on both machines. | Implemented, regression compiled only |
| D9. Custom launchers have no generated recipe | review/form.rs mode_tabs and services.rs generate | Medium | Offer an explicit base image and reviewed exec arguments for projects whose dependencies are already installed in the image. | Implemented, regression compiled only |
| D10. Standalone Node scripts attempted npm installs without a manifest | services/applications.rs profile and Launch::new | Medium | Separate bare Node entry points from npm and recognize common fixed Flask and Uvicorn commands. | Implemented, regression compiled only |
| D11. Fixed language versions could conflict with project manifests | review/form/setup.rs detected_setup and services.rs generate | Medium | Allow reviewed source image overrides without losing the install steps. Keep packaged service images fixed. | Implemented, regression compiled only |
| D12. Poetry projects with project metadata could bypass the lockfile or miss Uvicorn | services/applications.rs python_setup | High | Prefer Poetry when no requirements file takes precedence. Use the project virtual environment and add Uvicorn if undeclared for FastAPI. | Implemented, regression compiled only |

## Verification scope

Offline compile checks cover the tests. Image builds, container startup, network access, platform compatibility, credentials, database persistence and UI interaction require separate runtime verification. A generated recipe alone does not establish runtime compatibility.
