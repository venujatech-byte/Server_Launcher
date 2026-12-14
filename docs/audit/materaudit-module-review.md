# Non-Docker module review

Scope: source review plus Cargo compile/lint evidence, no commands sent to a live target. This table maps checked boundaries and follow-up risk, not runtime passes.

| Area | Evidence and current boundary |
| --- | --- |
| Servers/process lifecycle | `shared/service/lifecycle.rs` and `shared/procmgr/` own process state. Confirm that saved processes remain manageable after restart and that Windows process-tree cleanup works. |
| Custom scripts and saved commands | Both `src/scripts.rs` editions now isolate new run status. Local askpass uses protected files and best-effort cleanup. Remote sudo handoff and process/PID ownership still need a safer design and native checks. |
| Systemd/Windows services | `shared/systemd/services.rs` parses systemctl output and quotes unit operands; Windows management is separate. Review failed jobs and poisoned-state behavior on native systems. |
| SSH/file transfer | `shared/remote/transport.rs` and `shared/app/ssh/files/{backend,transfers}.rs` retain the selected target, quoted operands, destination checks and private staging. These are not proof against concurrent filesystem replacement; test transfers and cleanup on disposable hosts. |
| ADB/Tauri | The live cockpit uses bundled content, a CSP with self-only scripts and an explicit invoke handler. Keep vault secrets out of the webview. A native WebView/CSP test remains needed. |
| Sensors/apps/radios/power | Keep native branches and exact telemetry values during sharing. Collect per-tab CPU and native hardware, driver and package results before altering cadence or commands. |
| RDP/VNC | Shared transport/input and format diagnostics have a [native test matrix](../AUDIT-REMOTE.md). A queue or format acknowledgement is not proof of delivery, decoding or a visible result. |
| Configuration/autostart | Active JSON storage remains; the encrypted backup is separate. Don't enable a lock that bypasses saved credentials or independent subprocess requirements. |
| Updater/CI | HTTPS and content hash validation remain. The legacy feed prefers the portable update asset. CI uses full upstream SHAs and scoped tokens. Separate signature verification is not implemented. |
| Panics/dependencies | Release uses `panic=abort`; remaining `unwrap` and mutex assumptions deserve focused failure tests, not blanket suppression. See [dependency results](materaudit-dependencies.md). |

## Style inventory

[Literal-value inventory](materaudit-style-values.tsv) counts original non-Docker numeric literals for explicit color constructors, rounding, padding, spacing, stroke widths and text-size-like calls. The parser keeps exact spellings; not every `size()` call controls text. Computed values and palette bindings stay in code. Matched shared screens retained equivalent button styles, labels, IDs and handlers. Do not replace merely similar values to reduce the number of tokens.
