# Open depth audit work

- **Size and scope:** continue toward 30% fewer non-test Rust lines without cutting features or editing UI code. Prefer real backend simplification to line compaction. The measurements are in [AUDIT.md](AUDIT.md).
- **SSH/Docker performance:** collect a live baseline on an authorized disposable engine before changing pooling, batching, compression, or endpoint probing. Compare the same workload and link before and after. No speed claim is based on static source counts.
- **Native acceptance:** after authorization, verify the Linux and Windows app with disposable local and SSH engines. Exercise Dockerize review → build → start → preview and the existing lifecycle/log actions. Native desktop and packaging checks are separate from GNU cross-target compilation.
- **Credentials and trust:** implement explicit first-use fingerprint enrollment and review remote sudo credential transport without removing password support. Test migration, changed keys, and permission failures against disposable fixtures only.
- **Supply chain and lints:** track outstanding upstream dependency constraints, review yanked or unmaintained crates separately from vulnerabilities, and address remaining Clippy warnings in targeted batches that don't alter the UI.
- **Historical work:** retain the prior [app audit](../APP_AUDIT.md), [desktop roadmap](../AUDIT_FIX_ROADMAP.md), [remote desktop audit](audit/AUDIT.md), and [Docker audit](docker/AUDIT.md) until equivalent verification covers their open items.
