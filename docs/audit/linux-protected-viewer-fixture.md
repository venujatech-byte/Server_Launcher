# F-924: Linux protected viewer input boundary

The inherited RDP/VNC route consumes the existing bounded SLD1 frame and
never retries malformed inherited input through the standalone loader.
This change factors that unchanged source decision and adds an unrouted
parent preflight selecting one enabled host/protocol from authenticated
settings. It does not launch viewers or make arbitrary stdin/arguments
proof of a protected owner.

The admitted Linux subset excludes inline or saved SSH/desktop credentials.
Tunneled selections require a configured identity path or agent, not proof
of a working identity. Direct VNC can start without a saved password; RDP
still needs the existing in-viewer session password when connecting.

Linux Unix tunnels ignore the legacy configuration pathname. They use
an agent/key or a scoped OS credential passed to sshpass by descriptor.
The Windows password tunnel and general saved SSH askpass still depend on
legacy settings. Protected saved credential access requires a separate
scoped handoff; viewer lifetime and trust/sidecar authority still must
participate before activation. The fixture never contacts any server.
