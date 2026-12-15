# F980 · Protected cold-close worker accounting

High. At `9ab858a9`, e.g. `shared/app/services/lifecycle.rs:46`,
`shared/app/ssh/files/backend.rs:118`, `shared/apps/install.rs:616` and
`shared/service/streams.rs:215` detached their workers even if their UI
owner disappeared. A row, idle flag or terminal success could not certify a
safe close. The protected constructor now enables one registry before
startup. Finite Launcher tasks retain their joins; service/terminal readers
also retain their true EOF result. Admission starts before spawn. A busy
check does not change a job; a panic or failed pipe prevents a positive
receipt. Legacy, viewer and helper processes have no registry.

These receipts are not a lock by themselves. Local script and Cmds owners,
viewer processes, transfers and Docker work have separate registries. The
process-lifetime logger and retired-log memory recycler are not user jobs;
a log export is. Independent external terminals, editors and remote
programs remain independent. No process signaling or PID lookup is added.

Disposable Linux: three isolated tests exercise unprotected dispatch, busy admission,
successful close, rejected late admission, a failed pipe and a worker panic.
Normal cold close needs the corresponding protected-session and UI gates.
