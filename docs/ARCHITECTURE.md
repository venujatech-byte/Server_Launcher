# Architecture

The root Cargo workspace contains the Linux and Windows desktop packages and the non-published `launcher-core` library. The core currently shares the log engine. Both native app entry points and their original UI and frontend directories remain in place.

The backend is organized by responsibility:

- **Docker**: `shared/docker/` contains target-scoped transport, inventory, jobs, resource actions, and the Dockerize workflow. It reuses the existing OpenSSH connection. See the [Docker guide](DOCKER.md) and [implementation map](docker/CODE_MAP.md).
- **Host configuration and SSH**: credentials and transport helpers are shared while the platform process boundaries and host trust behavior are retained. The saved configuration schema keeps its native fields and defaults.
- **Remote Desktop, ADB and sensors**: common protocol, clipboard, device data, telemetry and infrastructure code is shared. Each native edition keeps the rendering and input behavior for its original features.
- **Package operations and scripts**: package job workers and script privilege helpers are shared. Setup, rendering, and platform command choices stay separate where they differ.

See [structure decisions](STRUCTURE.md), [security boundaries](SECURITY.md), and [verification evidence](AUDIT.md).
