# Linux cold activation fixture

This is a backend prerequisite and a disposable end-to-end fixture, not a
Server Launcher activation, startup change, migration UI, app lock, or backup
rotation. Only the exclusive reservation's canonical source pin is reusable.
It reads the existing private `servers.json` relative to the held profile,
won't follow aliases or fall back, and uses the same 64 MiB limit as ordinary
vault reads. It keeps the source bytes in zeroizing memory and checks current
name, generation and exact bytes. A change invalidates the pin; a read or
recheck does not exclude a noncooperating writer with the same user ID.

The fixture owns a fresh private config root and profile, locks the config-root
inode then takes the real exclusive profile reservation, and validates the
pinned input with the actual credential-free admission path. It creates a
real encrypted SLV1 file, independently reopens/authenticates it, checks the
exact admitted bytes again, syncs the synthetic stage, rechecks the source
and publishes `active.v1` last. It moves the same profile descriptor into the
active lease, and reads the authenticated candidate through that lease. The
fixture checks independent reopen, lock contention and clean retry, refused
admission without publication, and a genuine failed fresh unlock that leaves
a staged orphan. The fixture-only startup policy denies plaintext fallback
on an orphan or wrong factor; the application still has its existing startup
behavior. No legacy input is deleted, truncated or replaced.

Production still needs trusted config-root resolution and participation
by all cooperating writers/readers, descriptor-relative encrypted staging
and publication, durable failure/recovery handling, and active startup
routing. The fixture path writer is safe only inside its own disposable,
private layout and is not exposed as a reusable publisher. It does not prove
survival of a crash or power interruption, exclusion of legacy executables,
acceptance of production credentials, native Windows support, or that
configuration encryption/lock/rotation is enabled.
