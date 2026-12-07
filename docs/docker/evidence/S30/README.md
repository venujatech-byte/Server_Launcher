# S30 verification record

Code checked at `61a4af6` on Linux x86-64. This run covers compilation,
the test project's npm workflow, and the SSH recipe staging script. The
Docker engine and desktop workflow results remain open.

| Check | Result | Evidence |
| --- | --- | --- |
| Linux native edition | Passed compilation | `cargo check --tests --manifest-path server_launcher_rust/Cargo.toml` |
| Windows native edition | Passed cross-compilation | `cargo check --tests --target x86_64-pc-windows-gnu --manifest-path server_launcher_windows/Cargo.toml`. The check reported 18 existing warnings. |
| Locked Vite fixture | Passed on the host | Node 24.23.0, npm 9.2.0, Vite 7.3.8. Generated npm lockfile v3, ran `npm ci` and the production build, checked `dist/index.html`, and fetched the fixture page from the development server on loopback. The lockfile remained byte-identical after install and build. |
| SSH recipe staging | Passed over loopback SSH | A temporary sshd used a custom high port, dedicated Ed25519 key, and strict host-key checking. The launcher staging script handled a project path with spaces and an apostrophe, kept the existing project Dockerfile and ignore file, applied the exclusions, and removed its temporary stage. |
| Engine smoke test preflight | Passed local validation | Verified Bash command syntax, opt-in argument handling, explicit SSH quoting, and generated build-context archive contents. It stopped at Docker discovery before any engine mutations. |
| Disposable Docker engines | Pending | `docker` and `dockerd` were absent. No rootful or rootless socket was available. The host rejected the user namespace mapping needed for a temporary rootless engine. |
| Docker over SSH and private registry | Pending | The SSH fixture had no Docker engine. No separate Docker-enabled SSH host or disposable push registry was available. |
| Linux native desktop click-through | Pending | No launcher executable built from the verification commit was available. Workspace Rust verification uses `cargo check`. |
| Windows Docker Desktop click-through | Pending | No native Windows session or Docker Desktop engine was available. |
| Screenshots | Pending | Neither native desktop click-through ran against an engine. |

The repository's Rust test targets were type-checked. Running those tests
and completing the checks above require the corresponding test environments.
Use the [fixture harness and click-through](../../VERIFICATION.md) for the
remaining live runs.
