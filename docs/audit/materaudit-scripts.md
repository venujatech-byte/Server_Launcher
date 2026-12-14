# Script lifecycle audit

## F-651 (medium) — isolate restarted script state

In both editions of `src/scripts.rs` at `2612fe67`, local and remote runs give each new worker new logs and a cancellation flag but retain the old status Arc. The old watcher can then set the new run's status to completed or failed. Starting a run now allocates the status alongside the other per-run state and clears stale process identity before attempting a new spawn. The fixture compiles without launching any script. Runtime start, stop, and SSH behavior remain unverified. This does not solve arbitrary remote descendant cleanup, credential handoff, or all platform PID lifetime races.
