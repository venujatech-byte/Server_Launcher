# Cross-target Cargo audit

## F-652 (medium) — use one definition for background console suppression

On `2612fe67`, checking the entire workspace for `x86_64-pc-windows-gnu` fails at five existing `crate::commands::hide_console` references in shared Docker when compiling the other edition. Checking the Windows application package alone already works. Move the existing no-window policy to the shared core and re-export it at both command module boundaries; Windows gets the same flag, non-Windows retains the prior no-op, and Docker source is unchanged. This is cross-compilation plumbing, not a change to native runtime support.
