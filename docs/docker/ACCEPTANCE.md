# Docker acceptance matrix

S0–S29 record the checks performed when each step landed. S30 records later
engine runs and the pending desktop checks. Use the [S30 evidence record](evidence/S30/README.md)
for tested revisions and native package artifacts, and the
[Docker verification procedure](VERIFICATION.md) for the desktop runs.

| Step | Linux edition | Windows edition | Engine / SSH fixture | UI evidence | Notes / exact blocker |
| --- | --- | --- | --- | --- | --- |
| S0 | Passed: `cargo check` | Passed: `cargo check` | Not run | N/A | Docker CLI/socket and disposable SSH fixture unavailable; Windows GUI unavailable |
| S1 | Passed: `cargo check --tests` | Passed: `cargo check --tests` | N/A | N/A | Unit tests compile but were not executed; workspace Rust verification is restricted to `cargo check` |
| S2 | Passed: `cargo check --tests` | Passed: `cargo check --tests` | Not run | N/A | Classification tests compile but were not executed; live CLI/daemon/plugin probe blocked because Docker is not installed |
| S3 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | N/A | Contract tests compile. No disposable SSH host with Docker is configured. |
| S4 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | N/A | Windows GNU cross-check passed with existing warnings. Native runtime requires Windows and Docker Desktop. |
| S5 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | N/A | Queue cancellation and redaction tests compile. Live streaming and engine verification remain open. |
| S6 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | No Docker fixture or native Windows desktop. The workspace permits Rust compilation checks only. |
| S7 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Event revision requests refresh on reconnect. Inventory consumes it from S8. Docker and SSH fixture unavailable. |
| S8 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | No disposable engine. No native launch or screenshots. |
| S9 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Lifecycle tests compile. A disposable engine is required to verify mutations and data preservation. |
| S10 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Log buffer test compiles. No disposable engine for recent logs, follow, or log driver checks. |
| S11 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Stats parser test compiles. No disposable engine to verify samples or visibility transitions. |
| S12 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | Native terminal and SSH PTY sessions require a disposable container. |
| S13 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Form and argv tests compile. Container creation and port binding require a disposable Docker engine. |
| S14 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Loopback validation test compiles. No disposable SSH Docker engine to verify the listener or browser preview. |
| S15 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux. Windows GNU cross-check passed before final row layout edits. | Not run | Not run | Image ID test compiles. Live inventory, dependents, history, and UI require a disposable engine. |
| S16 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Removal preflight tests compile. Live mutations and external retagging races remain unverified. |
| S17 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Destination and secret validation tests compile. No disposable registry for live login and push. |
| S18 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | No-overwrite and checksum-order tests compile. Live archive round trip and SSH transfer require fixtures. |
| S19 | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | Not run | Not run | Digest hand-off test compiles. Live creation from a selected image requires a fixture. |
| S20 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | Build arguments and progress tests compile. Native build, check and image verification need disposable Buildx engines. |
| S21 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | Local staging shell smoke check passed extraction, checksum rejection, and cleanup. No disposable SSH Docker fixture for a full upload and build. |
| S22 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | Local smoke check of the remote file script passed creation, no-overwrite and cleanup. Live Compose and native UI checks require a disposable fixture. |
| S23 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | Default preservation, concrete resource names, and project identity tests compile. Live lifecycle and log following require disposable Docker Compose and SSH fixtures. |
| S24 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | Volume identity, safe names, and stopped-container attachment tests compile. Live creation, blocked removal, and native UI checks require a disposable engine. |
| S25 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | System-network protection, configured attachments, and operand validation tests compile. Live network operations and native UI checks require disposable fixtures. |
| S26 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | Cancellation, redaction, and read-only reconciliation tests compile. Live disconnect, cancel, and native UI verification require disposable fixtures. |
| S27 | Passed: `cargo check --tests` | Passed: Linux-host and Windows GNU `cargo check --tests` | Not run | Not run | Disk usage parsing and cache-only age scope tests compile. Live usage and cleanup checks require disposable Docker and Buildx. |
| S28a | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | N/A | N/A | Metadata fixtures compile for locked, unlocked, conflicting, unsupported, and dynamic Vite paths. |
| S28b | Passed: `cargo check --tests` | Passed: `cargo check --tests` on Linux | N/A | N/A | Template fixtures compile for static and development output, Node version conflicts, unlocked opt-in and loopback Compose ports. Docker CLI unavailable for live builds. |
| S28c | Passed: `cargo check --tests` | Passed: `cargo check --tests --target x86_64-pc-windows-gnu` | N/A | N/A | Local file-write fixtures compile for exclusive creation, replacement approval, changes after review, symlink rejection and temporary cleanup. Fixtures were not executed. |
| S28d | Passed: `cargo check --tests` | Passed: `cargo check --tests --target x86_64-pc-windows-gnu` | Not run: SSH fixture unavailable | Not run: Servers entry follows in S28f | Shared review panel follows the docker-4 SVG. The upload-overlay fixture compiles and covers generated files, existing ignore rules, and unchanged project files. Fixtures were not executed. |
| S28e | Passed: `cargo check --tests` | Passed: `cargo check --tests --target x86_64-pc-windows-gnu` | Not run: Docker and SSH fixtures unavailable | Not run: Servers entry follows in S28f | Ran SSH recipe staging locally with a quoted project path, existing files and ignore rules, and cleanup. Console and build fixtures compile. SSH-generated recipe files can be exported locally. |
| S28f | Passed: `cargo check --tests` | Passed: `cargo check --tests --target x86_64-pc-windows-gnu` | Not run: Docker and SSH fixtures unavailable | Not run: desktop session unavailable | Verified the Folder → Dockerize → Console order against the SVG and that the server-detail Start code is unchanged. The prefill and console-ownership fixture compiles. SSH project paths are retained for servers launched with a port in the current session. |
| S29 | N/A: documentation | N/A: documentation | N/A | N/A | Checked local links, Bash syntax, and generated fixture files without Docker or npm. Live verification is tracked under S30. |
| S30 | Passed: `cargo check --tests` | Passed: `cargo check --tests --target x86_64-pc-windows-gnu` | Passed: disposable local and SSH rootful engines and loopback registry. Separate rootless CLI fixture passed core workflows and a private TLS registry round trip. | Not run: current Linux binary and native Windows Docker Desktop unavailable | Two-engine CLI harness passed, and production and development Vite images served test pages from Docker. See the [S30 evidence record](evidence/S30/README.md) for exact coverage and remaining checks. |

## Phase 0 environment snapshot

| Requirement | Result |
| --- | --- |
| Branch | `feat/docker-management` |
| Existing workspace changes | Untracked `.venv/` and `ui_debug.py`; left untouched |
| Host | Linux x86_64 |
| Docker CLI / engine | Not available: `docker` is not installed and `/var/run/docker.sock` is absent |
| SSH tools | `ssh` and `sshd` binaries are installed; no disposable SSH/Docker fixture is configured |
| Windows + Docker Desktop GUI | Unavailable in this Linux environment |
| UI screenshots | Not captured; no Docker engine/UI workflow is available yet |
| Linux Rust baseline | Passed: `cargo check` in `server_launcher_rust` |
| Windows Rust baseline | Passed: `cargo check` in `server_launcher_windows` on Linux host |
