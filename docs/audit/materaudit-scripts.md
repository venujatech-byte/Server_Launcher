# Script lifecycle audit

## F-651 (medium) — isolate restarted script state

In both editions of `src/scripts.rs` at `2612fe67`, local and remote runs give each new worker new logs and a cancellation flag but retain the old status Arc. The old watcher can then set the new run's status to completed or failed. Starting a run now allocates the status alongside the other per-run state and clears stale process identity before attempting a new spawn. The fixture compiles without launching any script. Runtime start, stop, and SSH behavior remain unverified. This does not solve arbitrary remote descendant cleanup, credential handoff, or all platform PID lifetime races.

## Local Scripts shell retirement

Both editions keep a separate receipt for each admitted local script shell.
Manual and autostart launches share this entry point. UI status and visible
rows still reflect the existing behavior; deleting a row, restarting, or
pressing Stop does not complete its receipt. Completion requires a confirmed
OS wait result, both output reader joins, and confirmed cleanup of any recorded
temporary askpass directory. A failed launch resolves only when cleanup is
confirmed. Missing readers, errors, panics, or a dropped watcher leave the
receipt pending.

This bounded, non-signalling prerequisite is not wired to app lock or ordinary
close. It does not change Stop, SSH scripts, detached programs, or Cmds. A script
can leave a descendant outside the monitored shell and pipes; a finished
receipt is not proof of descendant, service, or remote completion. Locked
offline fixtures use disposable local processes and synthetic content only.
The Windows source branch is cross-checked, but native Windows and a live lock
transition were not run.
