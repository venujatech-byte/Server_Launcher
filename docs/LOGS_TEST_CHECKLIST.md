# Logs manual test checklist

- From the launcher, select **Logs** next to Settings. Verify the separate window is resizable, starts at 1040 × 720, and stays usable when the launcher is minimized. Select **Logs** again to focus the same window. Close it with Esc, reopen it, and verify the launcher is still running.
- Add a disposable server or run a saved command whose script prints one line to stdout, one to stderr, waits briefly, and exits nonzero. Watch the command change from Running to Failed. Expand it with Enter or Space and check the stream labels, ordering, timestamps, and Copy output.
- Try Ctrl/Cmd+F, a case-sensitive search, a regex with an unmatched bracket, and valid and invalid custom dates. Combine a server, source, level, and status. Verify counts, sorting, and grouping follow the current filters. Reset all filters.
- Pause live, generate output, and verify the visible rows stay frozen until Resume. Toggle Auto-scroll, Wrap lines, and Timestamps. Check a line longer than 10,000 characters and use Show more.
- Copy a row, then export the same filtered results to .log, .json, and .csv. Verify row order, timestamps, output and exit status, and comma/quote handling.
- Run a disposable command containing `--password=test-fixture-secret` that prints that same test value. Search for the fixture value in the viewer, exports, and JSONL file. Verify it appears as `[REDACTED]`.
- Set Settings → Logs to a small file size and retention count. Generate enough harmless output to rotate files, then restart and widen the date range to load older saved entries. Verify the warnings and live view still work if the path is unavailable.
- Turn **Save logs to file** off, produce new output, and verify the existing file stops growing. Restart to check the new lines did not persist. Verify **Delete saved logs** leaves live entries visible and **Clear logs** removes both live and saved entries after confirmation.

## Machine scope and responsiveness

- Create one host event and one remote event with different messages. Open Logs from This PC, then from the remote page, and verify search, counts, copy, and export stay scoped. Switch between two remote profiles with the same display name to confirm the viewer uses their IDs.
- Clear one machine’s logs and verify the other machine’s recent history is still available.
- With a busy process or substantial saved history, open Logs and scroll immediately. View changes should remain interactive while filtering and wrapping. Scroll past recent history or widen the time range and confirm the earlier entries load for the selected machine.
