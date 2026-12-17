# Dependency scan

## F-653 (maintenance) — remove unused direct RDP dependency edges

The pinned `ironrdp-session` already requires `ironrdp-bulk` with its default features. The two launcher manifests also listed it without any direct source reference or extra feature. Remove those redundant direct edges only. The same pinned compression crate remains in the lockfile and RDP session graph. Most other cargo-machete candidates are used through shared source paths (e.g. `des` in the VNC backend and `ironrdp-egfx` in the RDP graphics backend); do not remove them based on the scan alone.

## Advisory evidence

[RustSec](https://github.com/RustSec/advisory-db/tree/65a1036c9f9dd0462391d097dc7c0933d33e7e65) database commit `65a1036c9f9dd0462391d097dc7c0933d33e7e65`: cargo-audit 0.23.0 reported three existing vulnerability advisories (two for `quick-xml 0.30.0`, one for `rsa 0.10.0-rc.18`), plus 12 unmaintained, 11 unsoundness and 8 yanked warnings on the audited lockfile. cargo-deny 0.22.3 with default advisory settings additionally classed the `chrono` maintenance advisory as an error and reported 8 yanked warnings. No vulnerability was exercised, no maintenance warnings were suppressed, and no security-clean status is claimed. The XML transitives and pinned RDP cryptography need coordinated upstream upgrades and native verification. See the [RustSec XML advisory](https://rustsec.org/advisories/RUSTSEC-2026-0194.html), [second XML advisory](https://rustsec.org/advisories/RUSTSEC-2026-0195.html), and [RSA advisory](https://rustsec.org/advisories/RUSTSEC-2023-0071.html).

The same advisory database and cargo-audit produced identical vulnerability and warning counts on the original branch lock and the audited post-backup lock. No advisory was introduced by the new envelope dependencies in that comparison.
