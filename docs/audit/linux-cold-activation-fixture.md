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

## Protected settings write prerequisite

The typed cold-startup payload now retains an authenticated write session
within the original Linux root/profile leases. The session stores the
zeroizing data key and the authenticated envelope identity, never the
password, and does not use the original decrypted payload to build a save.
Settings must validate and canonically encode a new credential-free DTO
before attempting a write. A rejected DTO never reaches storage; unconfirmed
storage consumes the existing session and requires authenticated reopen.

The writer operates only on the held vault directory descriptor. It creates
one private, no-clobber encrypted pending file, syncs it and the directory,
checks the current generation, then exchanges the files atomically only on
filesystems supporting Linux `RENAME_EXCHANGE`. There is no weaker rename
or pathname fallback. The writer acknowledges the new authenticated inode
only after verifying the exact current and displaced ciphertext, including
their inode identities, and syncing the exchange. Only then may it remove
the specific verified displaced ciphertext and sync that directory change.
Any uncertainty before that point retains the pending evidence; existing
pending state prevents further writes and is never automatically replaced or
cleared. A failure during or after otherwise successful cleanup still requires
fresh protected reopen. This is not a crash-durability or mixed-version
process-exclusion guarantee.

This prerequisite does not wire app startup or the ordinary saver, invoke
F908 automatic history, or change runtime lock behavior. A future route must
retain the typed session and treat an unconfirmed write as a protected state
that cannot continue serving stale settings. The disposable fixtures exercise
successive saves and a fresh reopen, actual schema refusal, stale replacement,
pending evidence, and an exact-inode acknowledgment failure after a real
exchange. They do not simulate a power cut or overwrite any legacy source.

## App-owned dispatch, still unrouted

The Linux-target LauncherApp now owns an explicit legacy or protected storage
variant; the protected DTO and its two leases stay together through app field
destruction. Native Windows and ordinary legacy construction stay on their
existing path. A dormant protected constructor starts only from authenticated
DTO admission and skips the legacy SSH credential load/migration. It is not
called by normal startup or any helper.

The actual save funnel returns directly through the protected writer before
legacy credential staging/release or the plaintext file writer. Success hands
the caller the canonical acknowledged DTO. A refused candidate never writes;
an unconfirmed protected save retires the handle and cannot retry via the legacy
funnel. The fixture compiles the exact app dispatcher with a synthetic legacy
sink, checks real protected writes/reopen, and does not start a native app,
credential provider, services, scripts, or autostart.

Before exposing the protected constructor, fence the following together:

- Bind a fresh owned config-root capability to the selected per-user settings
  and sidecar location; route normal/desktop/login/update startup through cold
  admission before construction, never legacy on a protected/ambiguous result.
  Hold the inactive reservation for cooperating legacy sessions as well.
- Route independently launched saved SSH askpass, RDP/VNC standalone and
  framed viewer/tunnel helpers, and standalone ADB theme reads: they can still
  read a supplied/default legacy path outside this dispatcher.
- Full readable and saved-command export create caller-selected JSON files
  independently (`shared/storage/server_dialogs.rs`,
  `shared/storage/command_dialogs.rs`, `shared/app_storage.rs::export_json`).
  Encrypted backup export currently captures credentials before writing its
  separate file (`shared/storage/backup.rs`). Fence these routes before they
  can bypass protected state; no protected export policy is enabled here.
- Server/config JSON merge can load bound SSH/RDP/VNC references before
  calling the funnel (`shared/storage/merge.rs`). Saved desktop credential
  staging in the SSH editor and direct OS credential/provider calls also sit
  outside it. Do not rely on post-staging save refusal to prevent those
  side effects. Keep existing encrypted preview distinct from restore.
- Runtime actions that mutate/apply state before asking the funnel to persist
  need a protected failure policy; retiring the writer is not a live lock,
  worker quiescence or an instruction to revert every UI mutation.
  Do not enable scheduled history or live locking on the basis of this path.

No legacy file was modified by a protected save. Older executables still
do not honor the cooperative leases, and none of the earlier crash or native
runtime verification boundaries change.

## Independent legacy actions fenced at the app boundary (F-914)

The dormant protected app now refuses full and saved-command JSON file
import/export, the pre-save legacy merge, and encrypted backup export or
inspection before their pickers/readers/writers or credential capture. It
also refuses the SSH host editor before rendering can start OS credential
staging, direct host deletion and viewer launch before their dependent
operations, and the native app-at-login toggle. Certificate pin enumeration
and removal cannot use the legacy RDP trust sidecar in protected mode.
The Startup tab and command palette use the protected in-memory autostart preference instead
of requesting native status in this mode. Ordinary legacy behavior and
the existing Settings tabs, controls, and error displays are unchanged.

An active and a retired protected session cannot use these bypasses.
These are safety refusals, not protected implementations: trusted cold
restore (including exact Merge/Replace), safe backup/export, native
autostart, credential/SSH editing and child-reader handoff still need
protected routes. The fixture exercises the exact app guard before a
synthetic side effect and still allows it in legacy mode. No changes to
standalone helpers, root admission, startup routing, or runtime shutdown
ownership follow from this step. A general undo/publish policy for every
Settings control is also still separate.


### F-915: Linux root selection before storage admission

`linux_config_home` is the same lexical selector now used by the Linux
`ConfigFile` path: use absolute `XDG_CONFIG_HOME`, otherwise absolute
`HOME/.config`. It does not consult the filesystem, follow links, or change
the existing legacy fallback order. `ConfigRoot::resolve` separately walks
the selected path with no-follow directory descriptors. Every ancestor must be
owned by the user or by root and not writable by other users (the root-owned
sticky ancestor exception permits private fixture roots below `/tmp`). The
selected directory must be owned by the user and not peer-writable. An
absolute override is never replaced with HOME after a failed check. Parent
traversal, links, inaccessible/unsafe directories and identity drift block
protected admission. Historically usable aliases still get the same legacy
lexical path; current app startup is unchanged. They are not a trusted
protected directory or evidence that another path is unactivated.

No absolute selection and missing-root first use are separate outcomes, not
leases or ambient helper grants. No directories or lock files are created.
An existing trusted root with no profile does get the same shared root
reservation as other inactive starts. Hold the returned inactive lease
through any future legacy operation authorized by that check. A missing
config-home still needs a coordinated bootstrap before first activation.
Ambiguous storage, any protected namespace entry that cannot open correctly,
and a replaced identity never authorize plaintext. Typed app admission
rechecks the root after authentication before returning its session.

Production cutover still needs to classify the root before the askpass,
standalone/inherited remote viewer and ADB cockpit routes in Linux main, and
before the ordinary startup closure loads configuration/starts autostart.
The helper-facing `cold_profile` check is metadata only; it cannot grant
protected children inherited data. A future parent must pass an independently
authorized input rather than reviving ambient legacy reads. Keep the app's
root/profile leases through its lifetime and derive any sidecar paths from the
same checked root. Advisory checks on local filesystems coordinate only
cooperating code. This is not protection from stale binaries, unrelated
writers, or a same-UID directory replacement after the check.

## Cold restore review and independent rollback (F-916)

The dormant Linux restore controller owns an authenticated protected session
and a privately owned read-only backup descriptor. It authenticates the source
with its own passphrase and insists on the exact canonical, credential-free
runtime schema. The review keeps verified bytes and rechecks the encrypted
source descriptor and the recomputed candidate at explicit confirmation.
Replace uses the full source. Merge can only add servers with new IDs from a
backup with no other nondefault settings; it never rewrites existing records.
This is not a general Merge implementation or a legacy JSON restore.

Before the F912 exchange, the existing protected writer copies the starting
authenticated ciphertext into a new private file under the held vault
directory descriptor. The file is no-clobber, synced, independently reopened,
and authenticated; it is not an automatic history entry. The writer rechecks
the old generation, source and rollback prior to exchange and keeps F912's
acknowledgment checks. A refused input, stale generation, pending save or
rollback collision does not replace settings. If a later result is unconfirmed
after rollback verification, the controller reports the retained copy's
component and requires authenticated reopening, rather than retrying or claiming
that the destination was unchanged. An incomplete rollback file is not
automatically deleted or reused. This is not a crash or noncooperating
writer guarantee.

Disposable tests exercise both deliberate operations, bad source password and
schema, credentials, unrelated Merge settings, wrong confirmation, source
alias/staleness, destination staleness, collisions and retaining a verified
rollback after a later failure. Nothing routes a native Settings screen,
startup process, file picker, or legacy provider to this controller.


### F-917: Native application smoke in a synthetic-only debug executable

Run only on a disposable Linux test system with an isolated display, no
real HOME/XDG/service/SSH context, and a bounded process timeout:

```sh
cargo run --locked -p server_launcher --features protected-startup-lab -- --protected-startup-lab
```

This opt-in feature replaces the entrypoint only when targeting Linux with
debug assertions enabled. It additionally requires that exact sole flag
and rejects askpass, both remote viewer modes, and ADB cockpit before any
fixture creation or application side effect. Do not select the lab feature
for debug binaries intended for ordinary use. Default builds and the
standard release configurations use the original launcher entrypoint.

The lab accepts no profile path, password or data from the caller. It creates
a fresh private fixture in /tmp, exercises real marker publication, checks
missing/inactive, aliased, damaged and wrong-factor admissions, and then uses
the same typed startup, LauncherApp constructor and app save dispatcher.
A separate one-frame eframe wrapper holds the app and its leases until
window exit without invoking its usual background update. The lab skips
desktop integration, logs, reconnect/autostart, scripts, sensors, port
scanning, LAN discovery and updating. Its window-state path is in the
fixture. It checks a fresh authenticated reopen for the changed theme,
unchanged legacy bytes and marker identity, and acknowledged replacement of
the encrypted settings inode.

This is not enabled login/activation, a real-user lock screen, a normal
interactive UI test or a test of running background work. The standard
launcher, child paths, Settings UI, backup/restore and native Windows startup
remain outside the lab.

### F-918: Cold Data & Backup review in the disposable Linux lab

The same opt-in Linux debug executable accepts one alternative sole flag,
`--protected-startup-restore-lab`. The original `--protected-startup-lab`
continues to run the previous startup smoke. Neither mode accepts files,
factors, profile arguments, or helper requests. Both require a disposable
Linux test system and an isolated display, with no real HOME, XDG, service
or SSH context.

The restore window uses a single encrypted archive generated inside the
fixture. Enter the displayed **synthetic** backup passphrase in the masked
field; choose **Merge new servers** or **Replace all settings**, click
**Review backup**, and then click the distinct confirmation. A wrong factor,
Back, Escape or closing before confirmation publishes nothing. A verified
rollback must precede any active change. Once the cold window exits, the lab
drops the old session and performs a fresh authenticated admission, checks the
selected result and the independently authenticated rollback, and checks
that the source, legacy bytes and marker identity were unchanged. No
LauncherApp, provider or saved command starts in this mode. The synthetic
fixture is removed when the lab exits.

The panel is not mounted in the normal Settings window: that window still
uses the existing guarded refusal for any protected legacy backup operations.
This does not provide a production unlock/restart, file picker, merge or
replace UI, automated recovery, native Windows, or user-profile activation.
The passphrase check runs synchronously only in this small debug fixture;
the headless egui/real-writer tests do not verify focus or accessibility on a
native display, nor power-loss or process recovery on any OS.


### F-919: Authenticated descriptor-owned automatic copies

An acknowledged ordinary protected write can preserve the exact prior
settings payload as an authenticated managed-v1 copy under the vault's
private `automatic-backups` directory. It never changes a restore rollback,
and it uses no pathname vault fallback. The managed owner is a directory
identity namespace hint only; it is not lineage authentication. Previous
ciphertext is verified with the owned data key, its copy has a new header
nonce, and publication uses a synced fixed staging slot and no-clobber rename.
An unconfirmed primary does not create a backup. A snapshot failure is a
separate outcome and does not undo a confirmed primary or start the
five-minute successful-snapshot throttle.

This checkpoint does not enumerate or delete history. It intentionally
retains legacy, manual, unrelated and damaged files, and any unconfirmed
stage is left for explicit review. Bounded descriptor-based classification,
complete-set rechecks, and eligible deletion remain necessary before claiming
rotation. Existing manual and restore rollback routes are separate.

### F-920: Bounded descriptor-relative retention

After a confirmed automatic copy the protected writer now attempts to retain
ten authenticated managed copies. It never scans outside its held private
automatic history directory and does not route through the pathname-based
vault API. It reuses the managed-v1 filename/role and the bounds of 256 entries
and 768 MiB per complete scan, accepting only the current data-key lineage.
Unreadable matching candidates, invalid authentication, unfinished staging,
scan limits, inconsistent scans, or active generation drift block cleanup.
When deletion is eligible, two complete scans must agree; the active and
newly created snapshot generations are checked before deletion, and the
new snapshot is retained even if its timestamp is older. Only authenticated
matching generations are removed. Manual/imported/restore rollback files
are not enrolled.

An incomplete rotation leaves extra copies and is reported separately from
the acknowledged primary write and confirmed automatic copy. This mechanism
coordinates cooperative local descriptor holders, not older binaries or
noncooperating same-UID edits or filesystem races. Production startup remains
unwired.


### F-921: App Lock coordinator in a separate opt-in Security lab

The existing disposable Linux debug executable also accepts the sole flag
`--protected-app-lock-lab`, not a profile path, data, account, or another
flag. As for the startup and restore labs, use only an isolated disposable
display and real-user-free environment. The fixture opens only a freshly
generated encrypted private profile and runs fixed local helpers: two
owned pipe children and a hostless transfer capture. It does not construct
a LauncherApp or start saved commands, SSH, a network connection or a
service.

**Lock now** closes work admission, fences all three receipt registries and
requests shutdown by releasing only the owned stdin endpoints and setting
the transfer cancellation flag. The viewport polls the registries without
blocking against one four-second deadline. Actual OS exit, reader
retirement and capture/worker receipts—not hidden widgets, dropped rows or
a cancellation flag—authorize dropping the sole settings/key/lease before
displaying **Locked**. A missing, late or ambiguous receipt leaves the
session inaccessible in **Lock not confirmed**; it cannot resume work or
unlock. Exiting is not presented as a verified lock.

Unlock performs a new password check and descriptor admission in a
background thread against the originally selected root. Wrong factors and
an independent lease leave the state locked and work unavailable. This
slice does not enable the normal Security screen. Arbitrary script
descendants, SSH browsing and sessions, applications/services, Docker,
viewers, port/discovery workers, native Windows, and the normal runtime
close/reopen paths have not been certified.
