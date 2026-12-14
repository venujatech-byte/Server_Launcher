# First activation and legacy profile writers

This is an isolated Linux local-filesystem guard, not an enabled migration. The lock is on the
already existing private `server-launcher` profile directory inode, **not** on
`servers.json`, the `.launcher-vault` subdirectory, or either replaceable file.
The existing active-only `ProfileLease` locks this same profile inode exclusively,
but additionally requires a complete active layout. `ProfileTransitionLease` can
lock the inode before the vault directory exists. No startup, legacy saver, or
vault creation path currently calls it.

The guard starts with an already trusted open config-home descriptor and looks up
only the fixed no-follow profile component. It checks profile owner and mode 0700,
opens independent close-on-exec descriptors, and compares the held profile inode
with the currently resolved component. It does not trust environment variables,
resolve all ancestors, repair permissions, or create profiles. A canonical legacy
file, if present, must be a private single-link regular file. A first-activation
reservation requires that file; nothing falls back to another legacy location.

A cooperating legacy writer would need to hold a shared lock from **before** reading
the storage state through **after** its final write. First activation needs the
exclusive lock and must inspect state while holding it. Any vault directory entry,
including partial state or a dangling link, blocks legacy and first activation.
A new active holder waits for release and then independently checks the complete
layout. There is no cooperative legacy-write window after publication, because a
new shared holder then refuses the vault entry. For in-process handoff,
`promote` consumes the exclusive reservation and moves the same descriptor into
the active lease. It cannot promote a shared lock or continue with an incomplete
or replaced profile. Promotion failure drops the reservation and returns no lease;
the caller must not infer inactive state or fall back to legacy storage. Tests
check that an independent active acquisition still contends through the move.

The guard does not establish a safe canonical path resolver, durable commit,
exact source-generation pinning, authenticated migration, compatibility with
non-private existing profiles, or retirement of live legacy workers. The current
`ConfigFile::save_to_file` does not take any such lease and can resolve existing
symlinks or create directories. Older binaries and all other non-cooperators can
bypass this advisory lock; there is no exclusion across a mixed-version deployment
or across different profile inodes. Production integration must address those
limitations separately before publishing any active marker.
