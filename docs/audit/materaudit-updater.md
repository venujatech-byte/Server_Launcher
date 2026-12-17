# Non-Docker update audit

## F-650 (medium) — select the release's update-only Windows ZIP

At `2612fe67`, the legacy GitHub API fallback (`shared/updater.rs:126`) selected the full Windows distribution. The publishing workflow and `shared/release_manifest.py:18` publish a separate `-update.zip` that matches the staging allowlist; the full ZIP can contain additional files and is rejected by the staging code. Prefer a hash-bearing update ZIP and fall back to the old name only when no usable update ZIP is present. Retain exact version/repository path validation, HTTPS, SHA-256, size checks, and staging validation. The regression fixture compiles but was not executed; no updater, release download, or Windows install was run.
