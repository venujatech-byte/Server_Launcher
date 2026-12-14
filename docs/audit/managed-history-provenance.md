# Bounded automatic vault history

This is an isolated backend candidate, not enabled app backup rotation.
New automatic snapshots authenticate their role in an optional `managed_v1` SLV1
header field. The exact name contains the path namespace and a random 128-bit
snapshot ID. The namespace is a hash of the canonical active vault path, in
the platform's native encoding; the current data key must independently
authenticate the header and ciphertext. Names alone confer no authority.

Untagged SLV1 headers retain the original canonical byte encoding. Existing
backups and all new explicit/manual history and restore rollbacks are not
automatically deleted. This deliberately stops the automatic enrollment that
F755 used for new restore rollbacks; their explicit recovery is unchanged.
Explicitly editing a snapshot removes its managed role, even for a key-slot
change. Unedited historical copies retain the password/recovery slots from
when they were saved. Older builds without
`managed_v1` support cannot open the new tagged snapshots.

Under the same writer guard used to publish the live vault, cleanup scans at
most 256 directory entries and 768 MiB of matching envelopes per pass. It
requires a stable matching result on a second scan before deleting anything,
checks the current live generation, and keeps the newly published
snapshot even if its mtime is earlier than the others. Malformed, unsafe,
unreadable, or authentication-failing exact-shaped candidates stop cleanup.
Readable candidates without the correct authenticated identity are excluded
from deletion. A failed cleanup reports an incomplete cleanup, not a failed save.

A new data key at the same canonical path cannot prove ownership of existing
matching backups, so those files block cleanup until there is an explicit
operator decision. Moving a vault creates a different path namespace; older
snapshots are not enrolled into the new namespace. This assumes one trusted
local folder and cooperating writers, not containment against other same-UID
programs bypassing the advisory lock.


Automatic-history restore remains disabled. A future reader must resolve only
managed members under a leased private profile descriptor, verify the selected
schema and exact source and destination generations, and keep an encrypted
rollback before publishing. Uncertainty must require an authenticated reopen
without falling back to plaintext. Native Windows ACL/reparse behavior and
filesystem durability have not been tested by this backend candidate.
