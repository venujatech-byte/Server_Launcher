# Session sudo passwords

## F-210 (medium) — bound remembered credentials to five minutes

Both editions' `src/app.rs` at `2612fe67` keep local/remote remembered sudo passwords in ordinary session-long strings. A shared cache now expires from the time the user submits the prompt, rejects expired values even before cleanup, and removes/zeroizes them on the next existing UI update. In-flight actions own a separate zeroizing buffer. Reuse does not extend expiry. Existing explicit forget and remote-host removal still work. The change adds no timer and does not write a password to disk. This does not alter the legacy popup's text editor or claim all child-process credential paths are migrated. No native sudo operation was run.
