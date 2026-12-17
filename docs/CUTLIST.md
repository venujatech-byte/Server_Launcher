# Depth audit: cut list

Decision: retain every user-visible feature, including advanced Docker workflows and legacy Python launchers. No Tier B removal is approved. Component LOC below describes baseline size, not projected savings.

| Folder | Tier | Baseline Rust lines | Purpose |
| --- | --- | ---: | --- |
| builds | CANDIDATE-CUT (KEEP) | 1,784 | Image builds and Buildx UI |
| compose | CANDIDATE-CUT (KEEP) | 2,794 | Compose lifecycle and configuration |
| containers | CORE | 5,243 | Inventory, actions, logs, exec; also stats and previews |
| context_upload | CANDIDATE-CUT (KEEP) | 721 | Build context upload |
| dockerize | CANDIDATE-CUT (KEEP) | 4,389 | Project detection and Dockerfile generation |
| images | CORE | 2,494 | Inventory and image operations; also registry and archives |
| jobs | KEEP-SMALL | 3,489 | Job state and history |
| maintenance | CANDIDATE-CUT (KEEP) | 599 | Prune and maintenance |
| networks | CANDIDATE-CUT (KEEP) | 1,257 | Network management |
| page | CORE | 3,031 | Docker workspace and daemon onboarding |
| transport | CORE | 2,073 | Local and SSH Docker command transport |
| ui_kit | KEEP-SMALL | 1,100 | Shared controls |
| volumes | CANDIDATE-CUT (KEEP) | 1,023 | Volume management |

The README still documents the legacy Python desktop and terminal launchers. Replaced internal code may be deduplicated, but the user-facing entry points must not be removed.

Any future proposal to remove Compose, Dockerize, archives, registry operations, charts, events, preview forwarding, install dialogs, or other visible features requires an explicit change of scope.

## Non-Docker audit

No feature cut is proposed. The Tauri entry point powers the Android-device cockpit and stays live. The new audit consolidates equivalent implementations rather than removing panels or operations. Native coverage and the remaining LOC gap are tracked in [AUDIT.md](AUDIT.md).
