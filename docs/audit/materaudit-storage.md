# Storage and backup findings on materaudit

Locations refer to `2612fe67`. All inputs used for validation are synthetic. Neither the user's machine nor an actual personal settings file was accessed.

- F-200 · Medium · Linux `src/app.rs:1549–2041`, Windows `src/app.rs:1590–2149`. Two persistence, import and export implementations differed only in private credential-set naming, optional commas and redundant blocks (token comparison including strings and comments). Use one shared implementation; preserve existing behavior. Status: Linux and Windows GNU all-targets Cargo checks passed, behavior not run.
- F-201 · High · `shared/config.rs:38,48,412`, Linux `app.rs:1667` and Windows `app.rs:1731`. The current settings and full export serialize environment variables, HTTP headers and command text as readable JSON. Add a separate authenticated password/recovery envelope with a write-before-replace verification boundary. Status: Linux and Windows GNU launcher-core check and Clippy passed (existing log queue warning). Synthetic tests compiled, not run. No active storage migration or UI.

## SLV1 envelope boundary

- `shared/vault.rs` is a password and recovery **file primitive**, not a startup lock. An unlocked handle owns the 32-byte data-encryption key (DEK); a locked handle owns ciphertext only. The caller must zeroize its own copies. This does not change existing launcher persistence on its own.
- Wire order: four bytes `SLV1` (magic and version), big-endian u32 header length, canonical JSON header (≤8 KiB), 16-byte authentication tag, ciphertext and body tag (≤64 MiB of plaintext). The header contains a password slot, optional recovery slot, KDF, salt and nonces. No raw keys appear in the file.
- RustCrypto [Argon2id v19](https://docs.rs/argon2/0.6.0/argon2/) uses exactly [RFC 9106 §4, second recommendation](https://www.rfc-editor.org/rfc/rfc9106.html#section-4): 64 MiB, three passes, four lanes, 128-bit salt and a 256-bit output. Unsupported costs are refused before allocating memory. No native timing calibration was performed. A separately random recovery key is shown only at issuance by the API; losing all unlock methods loses access.
- RustCrypto [XChaCha20-Poly1305](https://docs.rs/chacha20poly1305/0.11.0/chacha20poly1305/) wraps the DEK separately for each slot. The DEK authenticates the canonical header as AAD with a fresh nonce and independently encrypts the body with the version prefix as AAD. This permits rewrapping without changing body ciphertext. Every data save uses fresh random nonces. Whole-file rollback is not prevented; old copies may still unlock using the old password.
- Creation never overwrites. Updated files use a separate advisory lock, check the previous version, sync and authenticate a sibling temporary file before replacement, then sync the parent on Unix. Newly created Unix directories request 0700 and files use private tempfile defaults. Existing directories are not chmodded. Windows filesystem ACLs and crash behavior need native checks.
- Existing `base64`, `getrandom` and `zeroize` dependencies encode recovery text, provide randomness and wipe buffers including Argon2 working memory. No bespoke cipher or hash implementation. Remaining integration: OS wrapping and fallback policy, all config readers, secure subprocess handoff, migration, backup rotation, import preview and lock UI. Never use this change as evidence that existing `servers.json` or exports are encrypted.

## Native credential provider

- F-202 · Medium · `shared/ssh_credentials.rs:183–226`. Windows launched PowerShell to call .NET ProtectedData. Call [user-scoped DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata) directly with the same UTF-8 password bytes, binding entropy and standard base64 blob; forbid UI and [wipe and release the result](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptunprotectdata). No credential rewrites. Status: UNVERIFIED on native Windows, including cross-reading old fixtures. Application credentials returned to existing callers are still Strings and need a separate lifetime audit.

## Read and validate legacy imports

- F-203 · High · Linux `app.rs:1853`, Windows `app.rs:1952`. Malformed full settings could be retried as server-only data and maps silently skipped invalid records. Parse into a complete candidate first, rejecting invalid rows, unsupported ports, empty IDs and duplicates before editing services. Reuse an existing SSH reference only on the same target with no entered password. Synthetic fixtures cover known array, wrapper, map, MCP and single-server shapes; no personal files supplied. Status: Linux and Windows GNU checks passed; fixtures compiled, not executed. This does not yet make persistence failures transactional.

## Encrypted export and count-only preview

- F-204 · High · Linux `app.rs:1667`, Windows `app.rs:1731`. The earlier JSON backup dropped SSH passwords but kept nonportable OS references. Provide explicit encrypted export with a separate typed secret map inside the ciphertext only. Require an unlocked source and a nonblank passphrase. Refuse to overwrite an existing backup or silently omit an unavailable saved credential. Preview authenticates the file and checks mappings; legacy JSON is read only when explicitly selected. Unix input opens use libc no-follow and nonblocking flags. Status: Linux and Windows GNU all-targets checks passed; no restore, live migration or UI activation in this change.

## Forward-compatible settings

- F-205 · Medium · `shared/config.rs:19,213,285`. The typed snapshot silently dropped unknown keys, including Windows-only remote desktop preferences when re-saved on Linux. Carry opaque fields on the config root, typed server records and global desktop settings. Keep per-record extras attached through edit; new records and deletions do not recover stale data from disk. Debug formatting hides values. Legacy readable export excludes these opaque fields; encrypted export includes them. Legacy imports do not merge foreign root extensions. Not a guarantee for nested credential-bearing profiles, scripts, actions, commands, device records or other object types; those require a separate version and sensitivity policy. Status: Linux and Windows GNU checks passed; synthetic deletion and round-trip case compiled, not run.

## Shared legacy dialog results

- F-206 · Low · `shared/app_storage.rs:81–262` after F-205. Four dialogs repeated serialization, filename handling and result/status construction. Keep their titles, filters, output order, host selection fallback and completion/error messages while sharing common paths. Status: Linux and Windows GNU all-targets checks passed. No native dialog runs.

## Legacy Merge transaction

- F-207 · High · `shared/app_storage.rs:94–104,143–280` after F-206. Both legacy imports changed live records before attempting to save, so a write failure could leave unsaved edits in memory. Stage a full candidate, reject conflicting active records, preview the already-parsed settings before Merge and install only after the atomic settings replacement. Keep runtime service objects and unrelated settings. Stage fresh credential IDs only, discard new IDs on failure, and retire replaced references only after commit. Linux Secret Service and the filesystem have no common transaction: a crash or failed cleanup can leave unreferenced fresh items. This is not a multi-instance lock, encrypted restore or Replace. Status: Linux and Windows GNU all-targets checks passed. Native dialogs, active-state guards and fault injection unverified.
