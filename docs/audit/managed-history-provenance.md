# Managed history: authenticated restore remains blocked

Existing SLV1 records authenticate their header and payload, not the file name
or the reason they were written. The automatic snapshot and manual rollback
paths use the same writer, header and data key. A managed-looking filename in
the correct directory plus successful authentication with the current data key
proves common key ownership, not that the Launcher made the file as a managed
snapshot. A copied vault or manual rollback from this key lineage would pass
those checks. Password and recovery-key rewraps do not change that lineage.

Do not add a "restore from automatic backup" reader or expose a data key on
this basis. Existing unmarked files have no provenance to recover retroactively.
Leave their bytes and original factors unchanged. A user may select an older
copy explicitly and supply its original supported unlock factor for a
whole-document, read-only preview. Never try to open unmarked entries with the
active data key or silently enroll, rename, delete or overwrite them.

Acceptance criteria for new, purpose-bound history:

- Commit authenticated managed membership when writing the snapshot. Bind it
  to the owning vault identity, history purpose and exact snapshot generation.
  Reject missing, stale, copied or mismatched membership, and never trim
  unknown entries. Require bounded enumeration and bounded envelope reads.
- Resolve only managed members under an already leased private profile
  descriptor. Refuse directory swaps, symlinks, hardlinks, wrong data keys and
  stale active generations. Recheck active and snapshot identity and generation
  before releasing verified bytes. The current Linux descriptor reader only
  covers the active envelope. Native Windows ACL/reparse verification is open.
- A restore must use the exact previously authenticated and schema-validated
  source. Recheck the selected source and destination at commit under the
  writer lease and keep an encrypted rollback. If publishing is uncertain,
  withhold restored state and require a fresh authenticated reopen without
  changing older copies or falling back to plaintext.
