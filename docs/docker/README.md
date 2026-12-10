# Docker in Server Launcher

Open **Docker** beside **Apps** in the native desktop app. Select **This PC**
or a saved SSH host and check the engine name and status before starting an
operation. The Docker page contains Containers, Images, Builds, Compose,
Volumes, Networks, and Jobs. To generate Docker files for a server project, open
**Servers**, select the server, then click **Dockerize** beside **Folder**.

## Where the code lives

Both desktop editions load the same [Docker module](../../shared/docker/mod.rs).
The [Docker page](../../shared/docker/page/mod.rs) wires the machine picker,
connection state, and resource tabs together.

| To understand | Start here |
| --- | --- |
| Which Docker engine receives a command | [Local discovery](../../shared/docker/discovery.rs), [SSH discovery](../../shared/docker/ssh_engine.rs), [command arguments](../../shared/docker/command.rs) |
| What refreshes when Docker changes | [Event stream and inventory revisions](../../shared/docker/events.rs) |
| How a mutation runs and how it can be canceled | [Job state](../../shared/docker/jobs/mod.rs), [per-engine queue](../../shared/docker/jobs/queue.rs), [output redaction](../../shared/docker/jobs/output.rs) |
| How an image is built or uploaded | [Build settings](../../shared/docker/builds/spec.rs), [Buildx runner](../../shared/docker/builds/runner.rs), [upload snapshot](../../shared/docker/context_upload/mod.rs) |
| How Compose review and actions work | [Config review](../../shared/docker/compose/review.rs), [action confirmation](../../shared/docker/compose_actions/mod.rs) |
| How Dockerize turns project metadata into Docker files | [Review dialog](../../shared/docker/dockerize_review/mod.rs), [template generation](../../shared/docker/dockerize_templates.rs), [file review](../../shared/docker/dockerize_review/files.rs) |
| How Volumes and Networks check container attachments | [Volume inventory](../../shared/docker/volumes/inventory.rs), [network inventory](../../shared/docker/networks/inventory.rs) |

## Engine support

| Engine | Linux native edition | Windows native edition |
| --- | --- | --- |
| Local Linux Docker Engine, rootful or rootless | This PC with a configured local Unix-socket context | Via a saved Linux SSH host |
| Local Docker Desktop in Linux-container mode | Outside the documented support matrix | This PC with a supported Docker Desktop named-pipe context |
| Linux Docker Engine on a saved SSH host, rootful or rootless | Saved SSH host | Saved SSH host |
| Docker Desktop in Windows-container mode | Unsupported | Blocked until Docker Desktop switches to Linux containers |
| Docker Desktop on Windows Server | Unsupported | This PC is blocked. Use a saved Linux SSH host. |
| TCP Docker endpoint or a Docker CLI context pointing to another machine | Use a saved Linux SSH host | Use a saved Linux SSH host |

These rows describe intended support. See the [acceptance matrix](ACCEPTANCE.md)
for the build checks and live checks recorded for each edition.

## Setup and permissions

- Install the Docker CLI and start the engine on the machine that runs Docker.
  On Windows, use [Docker Desktop with a supported Windows version](https://docs.docker.com/desktop/setup/install/windows-install/).
  On Linux, see [Install Docker Engine](https://docs.docker.com/engine/install/)
  and [Rootless mode](https://docs.docker.com/engine/security/rootless/).
- On Linux, the launcher account or SSH login must already be able to access
  the selected Docker socket. The launcher uses that account directly. Access
  to a rootful Docker socket can grant root-level control of the host. Have
  the host administrator configure access under their normal policy.
  [Docker Linux post-installation permissions](https://docs.docker.com/engine/install/linux-postinstall/)
- For SSH, save the host, SSH port, and login in Server Launcher. Configure
  its SSH key or agent and verify the host key. The SSH login needs Docker on
  its PATH and a Docker context resolving to a Unix socket on that host.
  Build uploads also use local `tar` and remote `tar` and `sha256sum`.
  Saving Dockerize files on the SSH host uses GNU coreutils.
- Builds, Dockerize builds, and build cache cleanup require the Buildx CLI
  plugin on the machine running Docker. Compose requires the `docker compose`
  CLI plugin. Some actions, such as **Check Dockerfile**, depend on the
  plugin version. [Docker Buildx](https://docs.docker.com/reference/cli/docker/buildx/)
  · [Install Docker Compose](https://docs.docker.com/compose/install/)

## Which machine does what?

| Input | Where it applies |
| --- | --- |
| Docker page machine selector | The engine queried by all resource tabs and used for new jobs |
| Dockerize source and project folder | The machine and directory read for project metadata |
| Dockerize **Build on** | The engine that builds, loads, and verifies the image |
| Build context or Compose file paths on SSH | Paths on the SSH host. **Upload from This PC** in Builds is an explicit exception. |
| Bind mount source | A path on the engine host |
| Published port | A port on the engine host. On SSH, **Open via tunnel** forwards a loopback binding to your computer. |
| Image archive export/import path | A local file. By choosing an SSH engine, you request transfer to or from that engine. |

On **This PC**, refresh discovers the active Docker CLI context from the
account's Docker configuration and pins the resolved local socket for
operations. On a saved SSH host, the launcher resolves the remote account's
context and pins its Unix socket. Inherited Docker context, endpoint, TLS, and
configuration environment overrides are cleared. A terminal command using
one of those variables can therefore show a different engine. The launcher
does not change the CLI's active context.

Jobs keep the target they started with when you switch machines. Inventory can
become stale when the event stream drops. After reconnecting, refresh inventory
and use **Recheck engine state** on the matching job.
An interrupted build or mutation can have an unknown outcome. Check the engine
before deciding whether to start a new operation.

Published ports default to `127.0.0.1`. **Expose on network** publishes on all
IPv4 interfaces. Docker network rules can bypass host firewall rules, so check
reachability from the networks that matter to you.
[Docker port publishing](https://docs.docker.com/engine/network/port-publishing/)

## Find an image on Docker Hub

Open **Images → Pull Image** and search for a repository like `nginx` or a
specific tag like `nginx:alpine`. Select a result to see recent tags, or use
**Find tag** for an older tag. The dialog checks available platform metadata
against the selected Docker engine. **Use tag** fills in the image reference.
**Pin by digest** fills in a fixed reference when Docker Hub supplies one.

Review the reference and target before clicking **Pull Image**. The pull runs
on **This PC** or the selected SSH engine, and **Jobs** shows its progress.
Tag lookup uses `curl` on the desktop. You can enter a reference directly for
private registries or when the public search is unavailable.

## Dockerize a Vite project

1. Open **Dockerize** beside **Folder**. The server's machine and working
   directory are prefilled. On SSH, this entry is available for projects
   launched with a port through **Start Server** in the current launcher
   session. Choose the build engine independently of the source.
2. Click **Detect Project**. Review the framework, lockfile, Node version and
   build command. Detection reads project metadata as data. The build itself
   runs project scripts inside Docker.
3. Choose **Production static** or **Development** and review the image tag
   and ports. **Production static** uses a Node build stage, copies the reviewed
   output folder to Nginx, and serves it on container port 80. Select the SPA
   fallback for client-side routes that should return `index.html`.
   **Development** uses a reviewed JSON startup command that binds Vite to
   `0.0.0.0` inside the container on the selected Vite port.
4. Open **Review Dockerfile** to inspect the generated files. Choose **Review
   files to save** for local projects. For SSH projects, review the files
   on the source host or export them to **This PC**. Read the diff and
   explicitly approve any replacement. Saving writes the selected files
   and leaves builds to the separate build action.
5. Open **Preview build steps**, review the context, and click **Build Image**.
   A local source can build locally or upload a reviewed snapshot to SSH.
   An SSH source builds on its own host using a temporary recipe and the
   project folder. Review the paths and exclusions before an upload.
6. Use the verified image ID to open **View Image**, **Create Container**,
   **Tag**, or **Push** on the original engine. A build loads an image.
   Starting a container is a separate action.

A valid npm lockfile uses `npm ci`. A project without one requires explicit
approval for `npm install`, which can resolve different versions on later
builds. Conflicting lockfiles, workspaces, known server-rendered projects,
unsupported package managers, and Node constraints the template cannot verify
need an existing or manual Dockerfile in **Builds**.

## Troubleshooting

| What you see | What to check |
| --- | --- |
| **Docker CLI missing** or **Engine unavailable** | On This PC or the selected SSH host, run `docker context show` and `docker --context CONTEXT info` as the same account, with `CONTEXT` replaced by the intended socket-backed context. Start the engine through normal host management, then refresh. |
| **Permission denied** | Check the account's existing access to the selected Unix socket or Docker Desktop engine. After an administrator changes Linux login permissions, sign in again before retrying. |
| **Unsupported context** or **Windows containers** | Confirm that the account's active context resolves to a local Unix socket or recognized Docker Desktop named pipe, as applicable. Switch Docker Desktop to Linux containers when needed and refresh. |
| SSH connection or authentication failure | Confirm the saved host, custom port, login, key or agent, and trusted host key. Once connected, check Docker using that same SSH account. |
| Buildx or Compose action is unavailable | Check `docker buildx version` or `docker compose version` on the machine selected for the operation. Install or update the missing plugin through the host's normal setup. |
| Upload review rejects the folder | Check for links, unsupported ignore rules, file permissions, and excluded build inputs. The upload limits are 12,000 entries, 32 MiB per file, and 512 MiB total eligible file data. Review the manifest for common credential files and other private inputs. |
| Vite runs but the browser cannot connect | Verify the app binds to all interfaces inside the container, the published host port maps to the right container port, and the container is running. Use **Open via tunnel** for a remote loopback binding. |
| Image push or pull is denied | Confirm the registry, repository, tag, and account permissions on the selected engine's CLI host. Use **Registry login** with the required credentials. |
| Removal is blocked | Inspect the named containers that use the image, volume, or network. An image may allow **Remove tag only**. A stopped container can still hold a volume attachment. |
| Compose reports a name collision | Open the existing project's exact files and working directory, or use a new project name. Use **Review config** and **Validate config** before running it. |
| Build cache cleanup is unavailable | Open **Jobs → Disk Usage**, refresh the report, and verify that Buildx is available. Cleanup requires review and confirmation of the age filter for unused cache on the default builder. |

For a disposable test environment and the desktop click-through, see
[Docker verification](VERIFICATION.md).
