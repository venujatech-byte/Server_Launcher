# F-932: RDP clipboard image toggle

The shared RDP client now checks an outbound image's admission epoch when
the local clipboard worker samples it, when the viewer and RDP worker accept
it, and when a prepared image response is taken for submission. Turning
image sync off retires existing offers even if it is immediately enabled
again. The next native poll can sample the current local image or photo
file under the new epoch even if it did not observe the toggle off. A
remembered remote write still suppresses echo, and Windows still compares
pixels, not epochs, when choosing whether a local copy precedes a queued
remote update. The unit fixture checks sample state without starting an OS
clipboard. An already-started write is not revoked; the toggle does not
retract data already handed off for sending or copied remotely.
Text, explicit file sharing, inbound image policy, and toolbar paint have
not changed. The optional X11-over-SSH worker's own transfer queue is not
covered by this RDP channel change.

## Native evidence still needed

On a disposable OS profile, build or verify the Windows and Linux binaries
from this exact change. Use matching RDP-only settings with no X11 override.
Check outgoing and incoming images separately with two different 3 × 2 RGBA
fixtures. Verify the under-icon activity in both directions, pixel contents
at each destination, and that the outbound label means bytes sent, not
remote paste success. Record the binary checksum, raw OS/version, direction,
viewer toggle, View Only, reconnect, and clipboard format. Repeat with a
normal text copy and manual file sharing while image sync is disabled.
Confirm clipboard image sync can be re-enabled and used for a fresh copy.
For a separate Linux boundary check, use the existing F-927 disposable
Xvfb fixture. It does not exercise RDP. GNU-target compilation is not a
native Windows result; do not report either platform as passed without the
matching run. See [native desktop verification gates](native-desktop-evidence.md)
for keyboard, credentials, pixels, and CPU/FPS.

Protected viewer activation is separate. The existing viewer still derives
RDP trust and window state from the legacy config path. The F-924 framed
selection does not authorize these paths. A protected route still needs
scoped trust and persistence authority (including a verified way to keep
the persistent trust feature), not a pathname or a new command-line flag.
