# Launcher Logs checks

**F-1000 · medium · shared/launcher_logs_view.rs:386, filter_entries.**
The old filter silently removed unnamed rows after excluding one server; it also copied
lines from after the selected end time into expanded commands. Both failed tests before
the change. The window now counts rows in its selected time range. Exclusions remove
only matching events. Command context stays chronological and within the range, including
when a query matches output rather than the command. A status exclusion still recognises
output from a run that began before the range if its metadata is in the snapshot.

The isolated Linux query benchmark used 105,000 chronological synthetic entries (one
command followed by 19 output lines), four warmups and the median of 15 runs, rustc
opt-level 2. For the same 899 visible entries, Last 15 min took 2,222 → 33 µs and
retained 836 rather than 99,750 output references. The full 105,000-entry filter took
10,088 → 6,961 µs. This measures the Rust query only, not file loading or desktop FPS.

**F-1001 · high · shared/launcher_logs.rs and shared/launcher_logs_view.rs.**
A fresh Today window silently capped saved rows at the latest 5,000. Scrolling was a
prerequisite for loading older matches, impossible when the search returned no rows.
Refresh only filtered memory. Opening, widening a range and Refresh now request selected
history asynchronously, separately from the 5,000-row live ring. Today stays the
default. All retained includes older surviving files for that machine. Refresh works
once while paused, without enabling live mode. A full live ring with new saves triggers a
background refresh in live mode. On close/switch the old history cache is released.
Retention, source/level controls, redaction and machine boundaries still apply; absent,
expired, corrupt and never-persisted rows cannot be recovered.

Disposable Linux egui runs drove LogsWindow and the real logger: 5,000 → 5,001 Today
rows across two files including an older search/export match, and 7 → 8 after an
external append and a paused Refresh. Range changes during a read, an open-window
rollover, switching hosts and retrying a failed read passed. No native display or
Windows run was used. Run the persistent-worker regression alone with
`cargo test --locked -p launcher-core --test logs_history`.

For the same full 60,000 synthetic rows across five JSONL files, four warmups and
15 samples per process, the isolated Linux loader median was 663 → 545 ms; peak
process RSS was 97,988 → 29,440 KiB. Time varies with host load. This compares full
history reads, not a capped preview. Large ranges still need memory proportional to
matching saved rows; this is not a paging or unlimited-retention guarantee.

**F-1002 · medium · shared/docker/jobs, shared/docker/page/mod.rs.**
Accepted jobs and engine restart results were absent from main Logs. Emit one System
notice on admission and on each actual state change, routed by local machine or stable
SSH profile ID. A notice contains only the numeric job ID, a fixed operation (or
"operation") and typed state. Do not copy labels, command lines, paths, endpoints,
credentials, diagnostics or output into these events. Existing persistence controls
apply. Loading old Jobs history does not replay notices.

An isolated Linux queue/worker/history/logger run used disposable command substitutes,
not Docker or a network. It observed 3 local and 9 remote notices, including queued
cancellation, preflight failure, simulated SSH status 255 (Unknown) and an engine
restart. Distinct private fixture values did not appear in notices. Reopening saved
Jobs history emitted no duplicates. This does not test a real engine or SSH server.

**F-1003 · high · shared/launcher_logs.rs, Run.**
A disposable marker registered after Run construction but before publication was
hidden in event/output bodies, yet still appeared in labels, structured command
fields, the formatted command and JSONL. Mask registered values before formatting
the command or publishing entries. Keep the stable machine ID, source and useful
unmatched text. This is prospective: newly registered values cannot clean records
already sent, and unknown values or transformed encodings are not covered.

A synthetic remote fixture exercised the real logger without connecting or executing
a command. Live and persisted entries passed. A separate isolated test checked
multiline detail, lazy grouped output/copy, JSON, CSV and text exports. No system
clipboard was written. Regression: `cargo test --locked -p launcher-core --test logs_redaction`.

**F-1004 · medium · shared/launcher_logs.rs, history_due.**
With only errors saved, one saved error followed by 5,000 live-only rows vanished from
an open Today window until Refresh. A disposable mounted egui case now shows 5,003
instead of 5,002 rows, counting two older rows. The logger counts every publication
but requires a successful write before requesting an automatic read. The same
integration regression checks that a second ring of live-only rows does not trigger
another read or persist messages excluded by settings.
