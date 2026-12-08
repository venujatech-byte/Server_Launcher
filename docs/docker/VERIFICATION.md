# Docker desktop verification

This is an opt-in run on disposable Docker engines and SSH hosts. Use a
native launcher binary from the commit under test and record that commit.
A compilation check confirms the code and test targets compile. Record
runtime results separately in [the acceptance matrix](ACCEPTANCE.md).

## Prepare the fixtures

Use an engine for each available configuration below. Record unavailable
configurations with the precise blocker.

| Configuration | Setup |
| --- | --- |
| Linux rootful | Local Unix socket, with access already granted to the desktop login |
| Linux rootless | The desktop login's local rootless Unix socket and context |
| Windows | A Windows desktop with Docker Desktop in Linux-container mode |
| SSH | One or more disposable Linux hosts with a Unix-socket Docker context, a non-default SSH port such as 2222, and a dedicated test key |
| Registry | A disposable private registry reachable by the test engines, with a trusted TLS certificate and a test account allowed to push to a fixture repository |

Configure the SSH hosts in both editions using their test keys and verified
host keys. Exercise at least two distinct engines in the same launcher
session. Use the same resource names on both engines to check isolation. Run
the following read-only checks on each Docker CLI host, as the account the
launcher will use. Replace `CONTEXT` with the context for the intended engine.

```text
docker context show
docker context inspect --format "{{.Endpoints.docker.Host}}" CONTEXT
docker --context CONTEXT version
docker --context CONTEXT info --format "{{.OSType}} {{.Architecture}}"
docker --context CONTEXT buildx version
docker --context CONTEXT compose version
```

For the rootless fixture, confirm that the context points to the login's
private Unix socket and that `docker --context CONTEXT info --format
'{{json .SecurityOptions}}'` includes `name=rootless`. An isolated
RootlessKit fixture on a host with rootful Docker needs its own data root,
runtime directory, and mount namespace. Follow Docker's rootless setup for
that distribution so the fixture does not inherit the installed daemon's
runtime paths. [Docker rootless setup](https://docs.docker.com/engine/security/rootless/)

On a Bash fixture host, choose a unique fixture ID and an unused host port.
Keep these values for the run. Before retrying a run, choose a new ID or
confirm that the previous fixture has been cleaned up.

```bash
export SL_TEST_ID="slcheck-$(date -u +%Y%m%d%H%M%S)"
export SL_TEST_HTTP=18080
export SL_TEST_ROOT="$(mktemp -d)/Server Launcher fixture"
mkdir -p "$SL_TEST_ROOT/build input" "$SL_TEST_ROOT/vite project" "$SL_TEST_ROOT/compose"

cat > "$SL_TEST_ROOT/build input/Dockerfile" <<'DOCKERFILE'
FROM nginx:alpine
COPY index.html /usr/share/nginx/html/index.html
RUN sleep 30
DOCKERFILE
printf '%s\n' '<title>Launcher fixture</title><p>Review build context</p>' \
    > "$SL_TEST_ROOT/build input/index.html"

cat > "$SL_TEST_ROOT/compose/compose.yaml" <<COMPOSE
services:
  web:
    image: nginx:alpine
    ports:
      - "127.0.0.1:${SL_TEST_HTTP}:80"
    volumes:
      - data:/fixture
volumes:
  data: {}
COMPOSE

cat > "$SL_TEST_ROOT/vite project/package.json" <<PACKAGE
{
  "name": "${SL_TEST_ID}",
  "private": true,
  "engines": { "node": ">=24 <25" },
  "scripts": { "build": "vite build", "dev": "vite" },
  "devDependencies": { "vite": "^7.0.0" }
}
PACKAGE
printf '%s\n' '<title>Dockerize fixture</title><p>Dockerize worked</p>' \
    > "$SL_TEST_ROOT/vite project/index.html"
(cd "$SL_TEST_ROOT/vite project" && npm install --package-lock-only --ignore-scripts)
```

Generate the Vite lockfile with Node 24 and npm on a fixture machine. Keep
that lockfile for all editions and record its hash and resolved Vite version.
Copy the fixture tree to the native desktop and the SSH source host as
needed. Preserve the spaces in the folder names. Use the same ID and tag
names on every engine. Keep test image tags, volumes, networks, container
names and Compose project names under the fixture ID.

To seed an identical image tag, volume and network on both engines, run
these commands on each disposable engine's CLI host with the same
`SL_TEST_ID`. Replace `CONTEXT` on each host.

```bash
docker --context CONTEXT pull nginx:alpine
docker --context CONTEXT image tag nginx:alpine "$SL_TEST_ID:seed"
docker --context CONTEXT volume create "$SL_TEST_ID-data"
docker --context CONTEXT network create "$SL_TEST_ID-net"
docker --context CONTEXT container create --name "$SL_TEST_ID-shared" \
    --mount "type=volume,src=$SL_TEST_ID-data,dst=/fixture" \
    --network "$SL_TEST_ID-net" "$SL_TEST_ID:seed"
```

## Opt-in engine smoke test

Run the CLI harness from the repository root with Python 3, a local Docker
context, and a separate SSH Docker engine of the same architecture. The SSH
key and verified host key must already be configured. Log in to the disposable
registry from both CLI hosts using their normal account configuration. The
registry value is a hostname and optional namespace, such as
`registry.fixture.example/launcher`.

```bash
python3 docs/docker/verify_engine.py --disposable \
    --local-context LOCAL_CONTEXT \
    --ssh USER@HOST --ssh-port 2222 --ssh-key /path/to/test-key \
    --ssh-context REMOTE_CONTEXT --registry registry.fixture.example/launcher
```

The harness checks that the targets resolve to distinct Linux-container
engines. On targets that support `buildx build --check`, it verifies that
checking the Dockerfile does not load the tagged fixture image. It builds
and starts fixture containers, checks attachments and
engine isolation, exercises Compose, and verifies image IDs after an
archive transfer and a push/pull. It removes the named test resources from
both engines. Retire the fixture repository on the private registry after
the run. If a disconnect prevents cleanup, use the printed fixture ID to
inspect and remove its resources after the target reconnects.

The CLI run covers the engines and fixture data. The desktop click-through
below covers launcher behavior, including reviewed uploads and cleanup,
reconciliation, SSH tunnel preview, and Dockerize.
[Docker build contexts](https://docs.docker.com/build/concepts/context/#local-tarballs)
· [Compose CLI](https://docs.docker.com/reference/cli/docker/compose/)

## Desktop click-through

Run the following on the Linux native edition and the Windows native edition.
Repeat target-specific cases where the corresponding fixture exists.

1. **Target and health.** Open Docker and switch between This PC and the saved
   SSH host. Check the version, endpoint, root mode where reported, and
   resource inventories against the CLI. Independently create a resource
   on one engine and confirm its event refresh affects that engine only.
   Use separate disposable configurations for missing CLI, daemon down,
   socket access denied, and Windows-container mode. Confirm the displayed
   state and that mutations are blocked until the intended engine is ready.
2. **Containers.** On one engine, create `SL_TEST_ID-web` from
   `SL_TEST_ID:seed` with loopback publishing from the chosen host port to 80.
   Use Networks to attach the fixture network. Optionally bind mount the
   fixture directory from the engine's filesystem.
   Start the container and visit the published page to generate a log
   entry. On SSH, use **Open via tunnel** and confirm the local forwarded
   page loads. Review Overview, Logs including follow, Stats and Exec.
   In Exec, open the terminal and run `test -t 0 && test -t 1 && stty size`.
   Resize the window, run `stty size` again, and confirm **exit** ends the
   shell. Repeat with the SSH fixture.
   During a separate SSH Logs check, disconnect the fixture and confirm
   that following stops, Follow and Reload recent are disabled, and
   captured output is still available to copy.
   Pause, resume and stop the container. If the SSH preview is open,
   verify that the local preview URL closes when the container stops.
   Restart the container, open a new SSH preview if applicable, and rename
   it. Remove it and confirm that the seed container's named fixture
   volume still exists.
   In a separate run, open a lifecycle confirmation and change the fixture
   name, state, or network attachment from the CLI. The launcher should
   require a new review before sending the action.
   Confirm the other engine's fixture resources show no changes.
3. **Images.** Pull a test image, inspect Overview, Layers and History,
   and tag the result with the test registry's hostname and repository.
   Open **Create Container** from the image and verify the selected image
   ID. With the test registry, review the registry
   destination, log in and push to the fixture repository. Confirm the tag
   exists on the registry. Export an image to a new local archive, repeat
   with the same path to verify overwrite protection, and import the
   archive on a disposable target.
   Compare image IDs before and after. Test **Remove tag only** and removal
   blocking with a fixture container attached.
4. **Builds.** Use `build input` and its Dockerfile for a local build, a
   build from a folder on the SSH engine, and an **Upload from This PC**
   build. Use a distinct tag for each and review the upload manifest before
   sending it. Check the Dockerfile, Context, Build log and verified image
   ID. Use **Check Dockerfile** if supported and confirm it creates no image.
   On a disposable target without Buildx, confirm that New Build explains
   the missing plugin and disables both build actions.
   On Windows, place a Dockerfile in a subfolder named `build input` and
   review an upload with `.\build input\Dockerfile` in the Dockerfile field.
   Confirm the manifest shows `build input/Dockerfile` and the SSH build uses it.
   Add an `.env.local` test file and a link to a test file outside the
   context in separate runs. The credential-like file should be excluded
   and the linked context should be rejected.
   Give `Dockerfile.dockerignore` and `.dockerignore` different rules and
   confirm the Dockerfile-specific rules determine the manifest. Edit that
   file after reviewing. A submitted build should use the reviewed snapshot.
5. **Compose.** Free the fixture port if used by another fixture service.
   Open the fixture Compose file under `SL_TEST_ID-compose`. Review and
   validate the config and confirm that containers have yet to be created.
   In a separate test copy, verify that `"8000-8009:80"` shows the full
   range with a **Public** warning, and `"127.0.0.1::81"` shows a
   dynamic port on loopback. Review `"${BIND_HOST}:${APP_PORT}:80"` with
   values supplied by the fixture's `.env`. The unresolved mapping should
   show **Exposure unknown** without printing the expression or its values.
   Exercise Pull, Up, Logs, Stop, Restart and Down. Confirm the Compose
   volume survives Down. With containers present, open a second copy at a
   different path with the same project name. Confirm Services reports the
   identity conflict instead of showing the first project's running status,
   and verify actions are blocked.
6. **Volumes and Networks.** Create a test volume in the UI. Verify removal
   of the seeded named volume is blocked by the `SL_TEST_ID-shared`
   container while it is stopped. Remove that container and then the
   volume. Create a test network, connect a fixture container, verify network removal is
   blocked, disconnect the container, then remove the network. Confirm
   built-in networks cannot be removed.
   Repeat Connect and Disconnect on a stopped fixture. Check that the
   configured attachment is listed while the container is stopped and
   that removal remains blocked until it is disconnected.
7. **Jobs and maintenance.** Start the slow build with **Ignore the build
   cache**. Queue a second build on the same engine, cancel it before
   dispatch, and confirm **Canceled** with no new image. Use the slow
   build to switch targets mid-build.
   Confirm the job and image belong
   to the original engine. Repeat with the SSH fixture disconnected during
   the build. Reconnect, refresh, and use **Recheck engine state** on the
   original target. Verify the app does not retry the interrupted job. Open
   **Jobs → Disk Usage**. Review the default-builder cache age filter, back
   out once, then confirm on the disposable engine. Verify that fixture
   containers, images, networks and volumes remain available.
8. **Dockerize.** Add a disposable server from the locked Vite project on
   This PC. For the SSH case, use **Start Server** with the copied project
   path, an unused port such as 18081, and the command
   `python3 -m http.server --bind 127.0.0.1 18081` on a fixture with Python 3.
   Open **Dockerize** beside **Folder**. Check
   prefill, review the production Dockerfile and build an image. Confirm
   the build creates no container. Use **Create Container** and visit the
   page. Repeat for Development on an unused published port. Verify the
   hand-off uses the original engine. Switch targets during the build and
   confirm progress stays in the owning server's console and keeps the
   original build engine in its prefix. Compare checksums of any pre-existing
   Dockerfile, ignore file and Compose file before and after a temporary
   build. Review an existing file diff and cancel its save. In another
   copy, review a new `compose.yaml`, create `compose.yml` before saving,
   and confirm that Dockerize refuses to add a second Compose file. Repeat
   detection on separate copies with the npm lockfile removed, with a
   second manager's lockfile present, and with incompatible Node
   requirements. Verify unlocked install needs opt-in and conflicting
   metadata is directed to a manual Dockerfile. Review a local-to-SSH
   upload including exclusions and repeat with a rejected linked context.
   In an SSH fixture copy, review files to save on SSH. Save a new file,
   review an existing file's diff, and confirm that changing it from a
   second session after review prevents the replacement. Verify that
   saving creates no build job.
   On a fixture with Docker Engine and no Buildx, confirm that **Review
   Dockerfile** and file saving still work. **Preview build steps** should
   explain the missing plugin before preparing an upload or enabling **Build Image**.
   With a local project that already has a Dockerfile, select the SSH
   build machine and use **Use existing Dockerfile in Builds**. Check
   that Builds opens on that machine with **Upload from This PC** selected
   and still requires upload review.
9. **Workspace regression.** Repeat key dialogs at a narrow window width
   and use Tab and Enter to reach their actions. Open Servers and exercise
   its normal Start and Console actions. Open Apps and browse Files on
   SSH, including the saved SSH server's Folder action.

## Evidence and cleanup

Record the platform, launcher commit, Docker version, plugin versions,
fixture name, expected result and observed result for each case. Label checks
that could not run with the missing prerequisite. Store screenshots from
test data under `docs/docker/evidence/<step-id>/`. Include the seven resource
views and key confirmation, upload, Dockerize review, build hand-off, and
disconnection states. Keep account secrets and private paths out of evidence.

On each engine, remove only resources created for the fixture ID. Remove
fixture containers first, then their networks and volumes, and remove
fixture image tags and registry repositories. If a Compose volume is left
after Down, remove that specific fixture volume. Close app-owned tunnels,
delete fixture archives and project copies, and retire the temporary SSH
key and test registry credentials with the disposable environment.
