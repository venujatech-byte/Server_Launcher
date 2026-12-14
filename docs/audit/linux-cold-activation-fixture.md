# Linux cold activation fixture

This is a backend prerequisite and a disposable end-to-end fixture, not a
Server Launcher activation, startup change, migration UI, app lock, or backup
rotation. The exclusive reservation's source pin and the Linux
descriptor-relative staged publisher are reusable backend pieces.
It reads the existing private `servers.json` relative to the held profile,
won't follow aliases or fall back, and uses the same 64 MiB limit as ordinary
vault reads. It keeps the source bytes in zeroizing memory and checks current
name, generation and exact bytes. A change invalidates the pin; a read or
recheck does not exclude a noncooperating writer with the same user ID.

The fixture owns a fresh private config root and profile, locks the config-root
inode then takes the real exclusive profile reservation, and validates the
pinned input with the actual credential-free admission path. The backend
creates a no-clobber private stage and syncs the orphan directory before any
ciphertext. It writes and syncs a real SLV1 envelope with the same envelope
writer and KDF used by the pathname vault API. It reopens that exact file
independently from the held directory descriptor, authenticates it, checks the
exact admitted bytes and current source/stage identities, then creates and
syncs the empty `active.v1` marker last, then rechecks the source and resulting
layout before reporting success. Once staging has begun, the original
reservation cannot promote until the staged publisher confirms completion. It moves the same profile descriptor into the
active lease, and reads the authenticated candidate through that lease. The
fixture checks independent reopen, lock contention and clean retry, refused
admission without publication, a failed fresh unlock that leaves an orphan,
an existing marker collision with required fresh reopen, and changed source
or staged generations. The fixture-only startup policy denies plaintext fallback
on an orphan or wrong factor; the application still has its existing startup
behavior. No legacy input is deleted, truncated or replaced.

Production still needs trusted config-root resolution and participation by
cooperating writers/readers, a protected startup entry and explicit recovery
for uncertain or orphaned transactions. The staged publisher needs the caller
to hold an exclusive trusted root reservation. If any marker sync or later
verification fails, it returns an error, leaves the files untouched and
requires a fresh protected open; it never drops back to legacy or repairs
the stage automatically. The tests verify ordinary sync operations, not
crash or power-loss survival, and do not claim exclusion of noncooperating
same-UID programs, production credential migration, native Windows support,
or that app encryption/lock/rotation is enabled.

## Cold startup block and typed ownership

The fixture now calls the reusable Linux admission gate. It consumes a newly
opened, trusted config-root capability and compares it with the intended root
inode. It holds a shared root lease throughout classification and through
the returned session. The only non-protected result is an explicitly inactive
profile; that result holds its admission leases but does not parse, create or
rewrite legacy files. The fixture calls the ordinary legacy loader only for
that result, including an owner-controlled 0755 profile and first startup. A present protected entry, even a link, file or orphan, can
never grant permission to read plaintext.

The protected path retains its exclusive profile lease and validates the
authenticated canonical, credential-free application DTO before exposing
`ConfigFile`. Missing factor, failed authentication/storage and authenticated
unsupported settings are distinct internal outcomes. No credential lookup,
autostart, process launch or product UI begins at this boundary. The future
main/helpers must resolve the trusted root, retain the returned leases for
the lifetime of settings use, supply the right configuration/sidecar paths, and
route saves to a proved encrypted writer before enabling active startup. These
fixtures do not change default launch, prove crash durability, or cause
noncooperating legacy executables to honor the protocol.
