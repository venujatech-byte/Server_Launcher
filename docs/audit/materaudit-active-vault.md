# Active vault prerequisites

Base: `d92ed081`. All fixtures are synthetic; the user's settings and native credential stores were not accessed.

- F-750 · High · `shared/vault.rs:204–228`, `shared/vault/file.rs:116–163`. Replacement accepted raw bytes and could be mistaken for a restore without first authenticating its source or validating its schema. Add an explicit restore transaction from an unlocked snapshot. Verify its complete payload, ask the caller to validate the schema, then reuse the no-clobber encrypted rollback under the destination's writer lock. Never write a plaintext restore output. Status: locked launcher-core all-target Cargo checks passed for Linux and Windows GNU. Runtime not run.
