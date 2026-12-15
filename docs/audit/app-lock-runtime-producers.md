# Linux App Lock: runtime ownership and admission

## F980–F985: what works on Linux

An **already protected** profile opens at the password gate. A busy, unsafe
or incomplete protected profile cannot fall back to readable settings.
This does not turn on protection for every existing profile, implement a
live lock overlay or inactivity timer, or establish Windows runtime support.

- **Settings → Security → Lock and close** asks for confirmation. Finish
  tasks and save edits first. An unconfirmed worker or unsaved change can
  prevent closing. The launcher checks retirement before requesting exit;
  a timeout is **not** a lock. The process must exit before a fresh session
  can take ownership. Independent programs and remote services keep running.
- **Change password** and **Set up recovery key** (or **Replace recovery key**)
  also require an idle, saved session. Write the 43 characters down in order.
  Hide the key and re-enter it with your password within five minutes of
  generation. Switching windows cancels entry. Cancelling a proposal leaves
  the previous key intact. Existing backups keep their original credentials.
- At startup, **Use recovery key** resets the password but does not sign you
  in. Enter the new password separately. Rejected input has a retry delay.
  If the write itself is uncertain, close and reopen instead of retrying.

On disposable Linux profiles, the normal desktop gate accepted a recovery
reset, stayed locked, rejected the old password after restart and accepted
the new password into **Restore backup** review. No restore was applied in
that check. The development startup lab drove the actual Security panel
with synthetic input, verified idle-only close and reopened saved settings.
The separate worker-coordinator lab is not a live in-process lock.

## Earlier producer audit (F923–F931)

The table and owner notes below describe the original in-process lock
investigation. Some fences then marked dormant are now used on explicit
idle-only close. Each receipt covers only its named process or worker.

| Producer / owning code | Evidence at that checkpoint | Limits for in-process lock |
| --- | --- | --- |
| Protected settings and writes: `shared/storage/{startup,cold_startup,settings_write_dispatch}.rs`, `shared/vault/profile*.rs` | Owned Linux root/profile leases, exact typed generation, acknowledged save, synthetic fresh unlock. | Ordinary startup still does not supply this protected capability to an audited whole runtime. Keep password/credential material out of globals and only drop the real live settings owner after a proven barrier. |
| Local Scripts: `server_launcher_rust/src/scripts.rs`, `shared/{script_drain,script_run_state}.rs` | F929 binds the actual Linux child at launch, fences new shell admission, and requests graceful shutdown of only that owned child. OS wait, true stdout/stderr EOF and askpass cleanup are separate evidence. | Ordinary lock is not wired. Unsupported or uncertain ownership, live children, remote scripts and detached descendants are not certified. |
| Local embedded Cmds: `server_launcher_rust/src/commands.rs`, `shared/script_drain.rs` | F931 closes the local entry before prompt/history or spawn, requests graceful stop only for its actual embedded shell, and needs OS exit plus both EOF reader joins. | Ordinary lock is dormant. Live/missing receipts, residual descendants, detached terminals, unrelated input/worker producers, and SSH are not certified. |
| SSH file data transfer: `shared/remote/ssh_transfer_drain.rs`, `shared/app/ssh/files/{backend,transfers}.rs` | Registry joins explicit transfer workers and observes their direct local captures. | File pickers and other actions (browsing, mutation, editor, clipboard/subprocess handoffs outside this registry) lack an app-wide fence and bounded stop proof; no claim about remote descendants. |
| RDP/VNC parent: `shared/remote_desktop/session.rs`, `session/owned.rs` | F923 fences the actual viewer launch/focus entry and requests close of owned local viewers. Separate supervisor records survive removed/replaced rows and report success only after a native child exit and joined parent pipe workers. | No ordinary lock caller. No certification of remote connections or remote services, native tunnel/proxy children, viewer-owned FFmpeg/recordings, detached tools, or full child-tree exit. |
| RDP/VNC viewer internals, setup and probes: `shared/remote_desktop/{viewer,setup,probe,tunnel,recording}.rs` | Viewer has private parent stdin and some direct child supervisors. Existing close/screen state is not a receipt for every tunnel, clipboard or recorder. | Prove ownership of all detached descendants and cleanup/output. Host-side setup/install scripts are separately authorized remote work, not kill targets. |
| Ordinary server services and Systemd: `server_launcher_rust/src/app/{startup,services,systemd}.rs`, `shared/app/services`, `shared/service` | Launcher can start/reconnect; close offers keep/stop and some local tools distinguish an owned child. | Respect keep/stop authorization; independent user/remote services must not be silently killed. Retire launcher-side observers, port monitors, log readers and mutation helpers separately. |
| SSH controls and discovery: `server_launcher_rust/src/app/ssh`, `shared/app/{ssh/listeners.rs,ssh/terminal.rs,popups}` | SSH is delegated to existing command/auth helpers and some request-local workers. | Known-host/credential readers, SSH sessions/tunnels, listener queries, host setup, remote power and PID mutations are not collectively fenced or certified; no remote kill to claim lock. |
| Docker: `shared/docker/{jobs,transport,page,containers/preview,compose,context_upload}` | F925 fences the actual local queue before work preparation and independently tracks its worker and reader joins for direct single-command jobs. | Extra helpers and pending/uncertain local receipts block certification. SSH workers, retries/reconciliation, unrelated Compose and Buildx/Dockerize/context preparation, streaming/logs, preview forwards, sidecar history, and all daemon/engine work are outside this proof. |
| ADB: `shared/adb` and both editions' ADB entrypoints | Separate window/runtime and independently controlled devices; some app/child paths already fenced for protection. | Owning a window is not owning the ADB daemon, device or all plug-in/API tasks. Opted-in child/runtime tasks need their own admission and receipts. |
| Packages, viewers and external apps: `shared/apps`, `server_launcher_rust/src/app/workspace.rs`, detached editor/terminal launchers | Package/workspace tasks may produce a result; external programs are separately launched. | Fence package mutations, verifiers/loggers and protect app-owned data passed to external tools; no general authority over detached programs. |
| Background refresh, logging, updates, native integrations: `server_launcher_rust/src/app/{runtime,listeners,sensors}.rs`, `shared/app/{listeners,sensors}`, `shared/launcher_logs*`, updater/startup/native integration | Several separate periodic workers and adapter paths, not one task owner. | Stop admissions before refresh, logs and writes mutate a retired generation. Distinguish device queries, embedded listeners, desktop/session helpers, update/restart, telemetry and callbacks; drain or prove independence. |
| Settings/backup/editor/trust/native providers: `shared/ui_kit/settings`, `shared/storage`, provider and SSH trust modules | Guarded refusals prevent known legacy side effects in dormant Protected; synthetic restore/rotation and exact reauthentication stay independent. | Inventory all direct path/providers, tools and sibling imports before active production routing; no plaintext fallback or key/provider caching that outlives lock. |

## F923: actual launcher-side viewer ownership

Both desktop editions use the same `Sessions` owner. Its lock admission check
runs before focusing an existing viewer, serializing its bootstrap, or
spawning. The same owner holds a receipt for every launched local viewer
even if its row closed or was replaced. Stopping only releases those owned
controls; the independent child supervisor can close/reap the directly
owned process even if its input pump is blocked. Normal focus, edit notices,
EOF close and the existing bounded graceful-close/kill decision remain. Idle
child supervision retains the existing 500 ms poll interval; an explicit
close wakes it immediately.
Stderr uses the existing bounded logged reader; stdout uses a bounded line
buffer and cannot mistake a truncated line for a control notice.

The caller supplies a deadline and must treat `Waiting` or `Unconfirmed`
as **not locked**. A row's closed flag, focus-channel disconnect, operation
request or parent process exit is not a receipt. An exit status without
confirmed stdout/stderr EOF and joined pipe workers also isn't a receipt.
The fence is monotonic for this owner; resume requires a new authenticated
application generation. Real remote viewers, tunnel descendants, native
Windows close behavior and whole-app lock were not exercised.

## F925: actual local Docker Jobs runner

The queue admission fence is dormant. It rejects new local submissions
before command preparation, including Compose's delayed command construction;
it disconnects only local queue wake senders. Already accepted jobs can finish
in their usual order and still obey ordinary cancel and grace handling. This
fence does not issue cancellation or stop an engine or container, and does
not establish an engine outcome. SSH job admission is a separate boundary.

For a local direct command without a separate preflight, a receipt needs an
observed local child exit, joined output reader with true EOF (when captured),
and joined per-target queue worker. Normal row publication still has its
existing short output deadline; a published or cleared success can coexist
with a pending reader or queue worker. An interrupted/uncertain wait, failed
reader or panic cannot become a confirmed receipt. A caller must impose its
own finite deadline and must not treat `Waiting` as locked.

A local task with unaudited preparation keeps retirement unconfirmed for the
generation rather than implying a complete fence: elevated input writers,
arbitrary preflights, Buildx/archiving, login and create payloads can have
separate source/transport actions that this runner cannot certify. Context
upload, previews, probes/streams and sidecar history outside the runner
need their own explicit ownership. No native Windows or actual engine
shutdown was tested.

## F929: actual Linux local Scripts ownership

The existing local-only script fence is dormant in the ordinary app. On the
Linux launcher it closes admission and requests graceful shutdown using only
a pidfd acquired from the actually spawned child before starting its waiter.
An already admitted launch that binds later still observes the request. No
numeric-PID fallback or new forced-kill path is used. Unsupported acquisition
or signaling leaves that request unconfirmed. The manual **Stop** behavior,
remote script path, title/status and UI layout are unchanged.

A real receipt requires an observed native exit, true EOF and join of both
output readers, and confirmed cleanup of recorded askpass artifacts.
Malformed text is still omitted from the displayed lines but is distinct
from an I/O failure. A dropped script row, sent signal or a live child that
ignores graceful shutdown cannot certify retirement. Reaching the caller's
wait deadline must leave App Lock unconfirmed. This does not certify remote
scripts/services, independent descendants, or native Windows shutdown.

## F931: actual Linux embedded Cmds ownership

The dormant gate now closes the actual local command path before changing
input/history or accepting a built-in. A synchronous built-in has no child
to wait for; a panicked or incomplete launch is not a retirement receipt.
The real embedded shell binds its pidfd before its waiter begins. Lock
requests graceful stop through the same owned-child registry as Local
Scripts, never through a PID fallback or a new forced-kill path. Already
admitted launches still observe the closed registry's stop request.

The direct child actually exiting and both output readers reaching EOF
and joining are required, even after the terminal row closes or says
success. Missing ownership, a failed reader, an unresponsive shell, or
an expired coordinator budget cannot certify lock. Ordinary Ctrl+C and
normal Cmds behavior are unchanged. The scope excludes SSH, detached
terminals, surviving descendants, platform GUI behavior, and the rest of
the application's input and producer gate. Global App Lock remains off.
