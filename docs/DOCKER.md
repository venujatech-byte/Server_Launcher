# Docker in Server Launcher

Use the [Docker workspace guide](docker/README.md) for setup, supported features, engines, and the Dockerize workflow. The [Docker code map](docker/CODE_MAP.md) points to the implementation.

1. Select **This PC** or a saved SSH server, then open **Docker**.
2. Use **Containers** to see existing containers, actions and logs. Use **Images** for images you pull or build.
3. From a saved project, choose **Dockerize** and review the Dockerfile and build context. Build an image first, then explicitly create and start a container.
4. For an SSH target, Docker needs to be running on that server. Local Docker is only required for a local target.

Use the [desktop verification checklist](docker/VERIFICATION.md) to exercise the actual UI. No live latency claims are made without the benchmark described in the [audit](AUDIT.md).

See the [installer audit](docker/INSTALLATION_AUDIT.md) for operating-system support and the checks still needed on disposable machines.
