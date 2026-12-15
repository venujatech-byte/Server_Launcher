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
