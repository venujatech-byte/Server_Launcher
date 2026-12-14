# Open depth audit work

- **Size and scope:** continue toward 30% fewer non-test Rust lines without cutting features or editing UI code. Prefer real backend simplification to line compaction. The measurements are in [AUDIT.md](AUDIT.md).
- **SSH/Docker performance:** collect a live baseline on an authorized disposable engine before changing pooling, batching, compression, or endpoint probing. Compare the same workload and link before and after. No speed claim is based on static source counts.
- **Native acceptance:** after authorization, verify the Linux and Windows app with disposable local and SSH engines. Exercise Dockerize review → build → start → preview and the existing lifecycle/log actions. Native desktop and packaging checks are separate from GNU cross-target compilation.
- **Credentials and trust:** implement explicit first-use fingerprint enrollment and review remote sudo credential transport without removing password support. Test migration, changed keys, and permission failures against disposable fixtures only.
- **Supply chain and lints:** track outstanding upstream dependency constraints, review yanked or unmaintained crates separately from vulnerabilities, and address remaining Clippy warnings in targeted batches that don't alter the UI.
- **Historical work:** retain the prior [app audit](../APP_AUDIT.md), [desktop roadmap](../AUDIT_FIX_ROADMAP.md), [remote desktop audit](audit/AUDIT.md), and [Docker audit](docker/AUDIT.md) until equivalent verification covers their open items.

## `materaudit`: non-Docker acceptance still open

- **Startup vault and lock:** integrate a single active encrypted store for the launcher and its independent credential consumers. Connect explicit OS-backed wrapping and encrypted rollback to the active store without a plaintext fallback. Implement an authenticated viewer/SSH secret handoff, validated migration, recovery and rolling backups. Keep old settings unchanged until native restore and migration pass. Decide how app lock gates autostart, tray, and second-instance launch without dropping jobs.
- **Backup restore:** encrypted export and read-only preview do not restore. Add Merge/Replace only when import can persist the whole validated candidate to the active encrypted store, validate credentials, snapshot before replacement, and preserve existing sessions on failure.
- **Native remote desktop:** use the [safe trace matrix](AUDIT-REMOTE.md). Confirm actual Windows keyboard and local→remote image behavior, including Windows RDP and xrdp. Obtain non-sensitive source and rendered samples before making any performance changes.
- **Performance and appearance:** collect actual before/after CPU and frame data. Confirm each preserved screen visually on both OSes; validate focus order and narrow window sizes in the redesigned Settings. No timing or pixel identity is inferred from a compile check.
- **Dependency upgrades:** review pinned upstream RDP and XML advisories in a dedicated native-tested change. Keep the existing ADB cockpit (Tauri) and other user-visible features. No cut is presently approved.
