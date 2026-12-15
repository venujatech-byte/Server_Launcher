# Protected direct RDP trust on Linux

This applies only to an already unlocked protected Linux profile with a saved
direct RDP endpoint. It does not activate a new vault, migrate credentials or
legacy certificate files, or add protected SSH, VNC, or RD Gateway support.

When the server presents a different certificate, compare the displayed new
SHA-256 fingerprint with the server administrator through a separate trusted
channel. The same certificate dialog shows the exact direct host and port, the
vault's current fingerprint, and the freshly presented fingerprint. Choose
**Replace vault trust** only after verifying that change, or choose Cancel.
Nothing is replaced just because the new peer can complete TLS. The launcher
rechecks the exact endpoint, old digest and authenticated generation, commits
the encrypted update, verifies its readback, and confirms the new pin before
using the session password for authentication.

A queued decision cannot start a write after its review or broker expires or
retires. Once the write is admitted, an already-started durable transaction can
finish; closing the viewer or losing the acknowledgment does not promise to
undo it. A failed or ambiguous result cannot release credentials. Reopen the
protected launcher to verify state after an ambiguous write. A failed or stale
review does not overwrite a newer saved pin.

An older build without the private active-body decoder cannot open an active
vault after its first encrypted pin is saved. Keep the original encrypted vault
intact and do not install an older binary over it expecting it to reopen the
same profile. An independently password-protected portable export can recover
settings in a compatible, readable profile; it is not a complete active-vault
rollback and does not contain the active keys, recovery slot, or local TLS trust.
Managed and portable restore in the current app keep the destination trust.
