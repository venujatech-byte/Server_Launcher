# Docker integration for Server Launcher

This plan adds a Docker workspace to the existing Linux and Windows desktop apps. It covers Docker Engines on **This PC** and on Linux PCs already configured over SSH. A user can manage Docker resources on a selected machine, create Docker files for a server’s working folder, build an image, and launch it as a container. The same workspace and controls apply to both local and remote engines.

## 1. User workflow

- Add a **Docker** workspace for the selected machine. On opening it, show the engine name, Docker and Compose availability, runtime state, and a refresh control. Offer Containers, Images, Compose, Volumes, and Networks. Add Builds and Jobs for running work and its output.
- Add **Docker** to the tools for each configured server. Open the project workflow using the server’s machine, working directory, name, configured start command, and port as defaults. Show and allow review of the project path, startup command, image tag, and target machine.
- Offer **Create Docker files** to preview and save a Dockerfile and a `.dockerignore`. Offer optional `compose.yaml` generation for a repeatable run configuration. Support opening an existing Dockerfile and choosing it for a build. Display existing files and ask before applying an explicit edit.
- Offer **Build image** and **Run container** as separate actions. Stream builds to the Jobs view and the server console when the job belongs to a configured server. After success, show the image ID and actions to inspect, run, tag, or push it.
- Show the target machine on dialogs that change Docker state. For a running container, distinguish the container port from the published port on that machine. Link to a published service only when the user can reach it from their PC.

## 2. Transport and project location

Use the Docker CLI first. This keeps Docker Desktop contexts, engine version negotiation, and the Compose plugin in Docker’s own tooling. Use structured command arguments and JSON output where the command supports it. Keep the transport behind a small interface so the UI does not depend on where Docker runs. [Docker CLI reference](https://docs.docker.com/reference/cli/docker/)

| Target | Command transport | Project folder used by the build |
| --- | --- | --- |
| This PC | Run the configured Docker CLI directly, with an explicitly selected local context. | The selected local folder. |
| SSH host, project already on that host | Run Docker on the host through Server Launcher’s existing SSH connection settings. | The approved host-side directory, using the SSH account’s permissions. |
| SSH host, project only on This PC | In a later phase, send a local context through an explicit Docker-over-SSH context, or transfer the reviewed files to a job-owned directory on the SSH host and build there. | The uploaded context. For the transfer route, show the destination and preview what will be sent. |

Start with local Linux, Docker Desktop on Windows, and Linux engines reached over SSH from either desktop build. Reuse saved SSH ports, keys, agents, host-key verification, and host IDs. For a remote command, use the existing POSIX shell quoting for every argument and directory path, and pass file contents through stdin or a file transfer API. Validate identifiers, use command-specific argument boundaries, and bind each operation to the original machine and project at submission. Never switch the user’s global Docker context. Probe rootless Docker too, since socket paths and contexts may differ. [Docker daemon access over SSH](https://docs.docker.com/engine/security/protect-access/) · [Rootless Docker tips](https://docs.docker.com/engine/security/rootless/tips/)

For Compose on SSH hosts, run from the remote project directory so relative paths, environment files, and bind mounts resolve there. For builds submitted from This PC, distinguish the client’s build context from the engine’s filesystem. A bind mount always refers to files on the engine host. Include the project path and Compose project name in workspace state so two projects with the same folder name can be managed independently. [Docker build contexts](https://docs.docker.com/build/concepts/context/) · [Docker bind mounts](https://docs.docker.com/engine/storage/bind-mounts/)

## 3. Dockerfile generation and builds

1. Resolve the server’s configured working directory. Read project metadata on the machine where it lives. Start with single-package npm projects that have a valid `package.json` and a declared script matching a recognized command such as `npm run dev` or `npm start`. Offer an existing Dockerfile or manual editing for unrecognized commands, workspaces, or other package managers.
2. Preview the generated files. Suggest a Node base image, allow the user to choose the major version, and show any conflict with the project’s declared Node version. Prefer `npm ci` when an npm lockfile is present. For unlocked projects, show that `npm install` can resolve different versions across builds. Render the startup command as a JSON argument array.
3. Use a development template for `npm run dev`. For a recognized Vite script, suggest binding to `0.0.0.0` inside the container and using the configured container port. Make both settings editable. Publish to loopback on the selected Docker host by default. Exposing a service beyond that host should require an explicit bind address.
4. Create files with exclusive writes, report existing files individually, and show a diff before editing one. Exclude common local dependencies, version control metadata, and secret-bearing files from generated build contexts. Explain that a `.dockerignore` is project-specific. Use BuildKit secret mounts for private registry credentials or other build secrets. [Node.js development containers](https://docs.docker.com/guides/nodejs/develop/) · [Docker build secrets](https://docs.docker.com/build/building/secrets/)
5. Build with an explicit context directory, Dockerfile path, and image tag. Capture the exit status and verify the resulting image on the intended engine. For a build using a non-default Buildx driver, request an output that is usable for the selected action, such as a local image load or an explicit registry push. Builds should make the output location visible. [Docker Buildx build](https://docs.docker.com/reference/cli/docker/buildx/build/)

Example generated files for a locked Vite project. The Node major and port are examples.

```dockerfile
FROM node:24-bookworm-slim
WORKDIR /app

COPY package.json package-lock.json ./
RUN npm ci
COPY . .

EXPOSE 5173
CMD ["npm", "run", "dev", "--", "--host", "0.0.0.0", "--port", "5173"]
```

```gitignore
node_modules
.git
dist
.env
.env.*
!.env.example
.npmrc
*.pem
*.key
```

```sh
docker build --progress=plain -t portfolio:dev .
docker run --name portfolio-dev -p 127.0.0.1:5173:5173 portfolio:dev
```

## 4. Docker controls to deliver

| Area | Controls |
| --- | --- |
| Containers | List all states, inspect, create/run with validated ports and mounts, start, stop, restart, pause, unpause, rename, remove, view live logs and resource usage, and open an explicitly requested exec terminal. |
| Images and registries | List tags and image IDs, inspect layers and metadata, build, pull, tag, push, remove, and import/export image archives. Use Docker’s registry credential helper where available. Show the selected registry and tag before publishing. |
| Compose | Open or create a Compose project, validate its config, and show services and dependencies. Support build, pull, up, stop, restart, down, logs, and status. Make volume deletion and orphan removal separate choices. |
| Volumes and networks | List, inspect, create, connect or disconnect where applicable, and remove. Show attached containers before removal. Provide backup and restore for volumes as a follow-on, with a preview of source and destination. |
| Builds and maintenance | Stream build output, view available disk usage, and prune selected unused resources. Give each maintenance action its own confirmation with the target machine and resource type. |
| Engine and advanced controls | Show engine details, connection health, and version capabilities. Add optional daemon service controls through the existing service-management flow. Keep advanced operations such as multi-platform builds, Buildx builders, and Swarm in later phases with their own capability checks. |

Use IDs from the selected inventory rows for mutations when Docker supports them. Avoid parsing human-readable output for important state. Allow inspect and log viewing independently of write controls. Follow the selected container’s logs as a bounded stream, and refresh inventory on a worker at a limited rate. Use a reconnectable Docker events stream later, with a full refresh after a gap. [Docker CLI reference](https://docs.docker.com/reference/cli/docker/) · [Compose config](https://docs.docker.com/reference/cli/docker/compose/config/) · [Docker events](https://docs.docker.com/reference/cli/docker/system/events/)

## 5. What to reuse in this repository

- The local command runner and server output already have a path for streaming both output streams. Reuse `execute_logged_action` from the platform `service.rs` files, with direct Docker arguments for local execution. Keep Docker operations outside the ordinary server action shell builder so each action has a typed target and structured arguments. [Linux command runner](../server_launcher_rust/src/service.rs) · [Windows command runner](../server_launcher_windows/src/service.rs)
- Add the Docker page to the existing machine navigation. Reuse the saved SSH profiles, host-key verification, remote timeout policy, and connection lifetime handling. Add optional per-machine Docker settings with defaults compatible with existing configuration files. [SSH command helpers](../server_launcher_rust/src/remote.rs) · [SSH workspace](../server_launcher_rust/src/app/ssh.rs) · [Host configuration](../server_launcher_rust/src/config.rs)
- Put shared Docker operation types, inventory parsing, and file generation in a shared Rust module. Keep platform process launch details and the egui page integration in the respective application trees. Reuse the current dialog components and compact table styles.
- Use the central logger for operation summaries and exit status. Attribute each operation to its selected machine and, when applicable, the configured server. Keep raw build output bounded in the Jobs view. Record progress when Docker reports it and show an indeterminate state otherwise. [Central logger](../shared/launcher_logs.rs) · [Package manager job patterns](PACKAGE_MANAGER_ROADMAP.md)

## 6. Permissions, jobs, and recovery

- Distinguish missing Docker CLI, unavailable daemon, denied socket access, unavailable Compose, and SSH failure. An SSH login alone does not imply Docker access. Rootful Docker socket access and membership in the Docker group grant root-level privileges. Support the user’s approved rootless or rootful configuration and keep elevated actions explicit. [Docker Linux post-installation](https://docs.docker.com/engine/install/linux-postinstall/) · [Docker rootless mode](https://docs.docker.com/engine/security/rootless/)
- Keep Docker and registry credentials out of command strings, configuration backups, and logs. Use credential helpers or secure stdin for a user-approved login. Redact launch arguments and output before persistence. Handle `docker inspect` and expanded Compose configuration as potentially sensitive because they may include environment values.
- Use background workers and a per-machine job queue for mutations. Allow cancellation before dispatch and cooperative cancellation where supported. After an SSH interruption, report the final state as unknown until inventory or job status can be reconciled. Avoid retrying an uncertain create, push, or delete automatically. Add durable job IDs and remote cancellation only when a host-side job runner is available.
- Preview destructive effects. Make force-remove, removing volumes with Compose, registry pushes, and broad prune explicit. Display dependencies and preserve errors so the user can resolve conflicts safely.

## 7. Delivery order and acceptance checks

| Milestone | Done when |
| --- | --- |
| 1. Discovery and container control | Both desktop builds can select This PC or an SSH host, detect Docker, list resources, and start, stop, restart, inspect, and view logs for the selected container. |
| 2. Server project workflow | An npm server can preview and create Docker files, build an image, and run it. An existing Dockerfile works without regeneration. Test local and host-resident SSH projects. |
| 3. Compose and resource management | Compose projects, images, registries, volumes, and networks have the controls above. Remove and prune dialogs identify the affected machine and resource. |
| 4. Transfer and advanced operations | A local project can build on the chosen SSH engine. Reconnect and reconcile interrupted jobs. Add volume backup/restore and advanced engine operations where supported. |

Test Docker unavailable and permission-denied states, Docker Desktop, rootless and rootful Linux engines, a custom SSH port and key, and two remote hosts with the same resource names. Cover quoted paths, locked and unlocked npm projects, existing Dockerfiles, port collisions, missing Compose, and disconnects during builds. Verify that output, mutations, and cleanup belong to the selected host even if the user changes machines during a job. Run crate checks for both desktop apps and exercise the end-to-end workflow on disposable Docker resources before release.
