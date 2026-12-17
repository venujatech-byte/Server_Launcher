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

## F981 · Explicit close of an authenticated Linux session

High. The Security page previously reported the absence of a startup lock
even for an authenticated profile. **Lock and close** now asks once more
before it exits the desktop, forgets a pending confirmation on focus loss,
and never switches to a live "locked" overlay. The next launch must use the
protected startup gate. No shell command, process signal, automatic save,
idle timeout, Windows activation or change to ordinary Quit is added here.

A mismatched or pending save, stale root, tampered generation, unsaved
editor, running server, active viewer, transfer, package operation, command
or registered background job blocks the request. Finish the work and retry.
After Docker or Dockerize has been opened, this shortcut conservatively
declines for that session: history, hidden rows and even an idle local queue
cannot certify every engine, SSH and preview helper. Finish jobs, then quit
normally. Independent external programs and remote services stay independent.

Once admission closes, only retirement frames are dispatched. They ask
existing owners for real wait/read/join receipts without signaling them.
An uncertain receipt is never called a successful lock. Teardown releases
the authenticated session; protected egui memory is not persisted. Neither
the legacy Windows edition nor an unprotected Linux profile advertises the
control. The normal Linux authentication entry and migration eligibility
are separate from this close coordinator.

The disposable startup lab exercises the real constructor, unsaved and busy
refusals, save, Security pointer events, blur, cancel, confirmed close, a
real eframe retirement frame and wrong/correct password reopen. The owner
fixtures use synthetic local children only, not external machines or RDP.

## F982 · Direct children and output receipts

A joined desktop task need not have a successful child wait. A protected
launch now gives each private Run object its own child receipt. Logging
can be disabled (every log ID is then zero); neither PID nor log ID is
an authority. Repeated events cannot release a different run. A failed
wait, missing finish, failed Apps reader or failed nested join holds the
close gate. Ordinary output, redaction and process control are unchanged.

A Linux launcher-created PTY master reports EIO on final slave hangup.
Only EIO plus an observed POLLHUP on that same owned master is EOF; ordinary
pipes and unrelated errors remain unconfirmed. Local fixtures check the
remaining tail bytes, old and repeated receipts, logger behavior and the
unprotected path. No native Windows or remote desktop was exercised.
