# Linux local Cmds retirement

The embedded Linux Cmds path owns one shell child and two output pipes, not a
PTY. A separate receipt is reserved before spawning. Success, Ctrl+C, loss of
the terminal row, or an empty UI does not prove retirement. The wait must
supply a real exit status and both logged reader threads must join after EOF.
Failed wait, missing or panicked readers, read errors, and dropped receipts
keep the bounded drain closed. A process that was never spawned resolves the
reservation without claiming it waited or read any output.

No ordinary close, Ctrl+C, detached terminal, or SSH path is changed. Windows
has a separate child watcher and is not covered. A descendant that closes the
inherited pipes can outlive the shell independently; it is not certified by
this receipt. The admission/wait API is not wired into Lock Now or startup.
