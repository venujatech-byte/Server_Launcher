# Dependency advisory follow-up

Baseline: `d92ed081`, RustSec database `65a1036c9`. No vulnerable payloads were exercised.

- **F-770:** [RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html) requires `rsa >= 0.10.0`. Both editions' locked IronRDP connector and gateway depend on SSPI 0.23, which with Picky and Winscard pins `rsa = 0.10.0-rc.18`. [IronRDP #2699](https://github.com/Devolutions/IronRDP/pull/2699) updates the connector and gateway together to SSPI 0.24 and Picky rc.31, permitting the stable RSA release without disabling features.
- **F-771:** [RUSTSEC-2026-0194](https://rustsec.org/advisories/RUSTSEC-2026-0194.html) and [RUSTSEC-2026-0195](https://rustsec.org/advisories/RUSTSEC-2026-0195.html) require `quick-xml >= 0.41.0`. The older separate 0.30.0 instance comes from eframe 0.29 → AccessKit → AT-SPI → zbus-lockstep 0.4 → zbus_xml 4.0.0. Updating the already patched 0.41/0.42 instances would not remove this one.

## F-770 result

The new IronRDP revision is `64e7e5af293e117e352512a9243f2941d90226b9` in both manifests; all existing features remain selected. The coordinated lock update uses SSPI 0.24.0, Picky 7.0.0-rc.31, Winscard 0.5.0 and RSA 0.10.0. SSPI also moves the compatible Rustls minimum from 0.23.46 to 0.23.48, resolving 0.23.49. The old Reqwest 0.12 dependency drops out; Reqwest 0.13 and its platform-verifier dependencies remain. No lockfile entries were edited by hand.

Locked Linux and Windows GNU all-target checks passed. The updated Rustls ring and IronRDP audio compatibility APIs emit deprecation warnings; this change does not select a different TLS provider or audio mode. The same Cargo Audit database sees two vulnerability advisories after this commit, down from three. Existing non-vulnerability advisory categories remain. Native direct/NLA, smart card, Gateway (with and without MFA), graphics and audio behavior are not verified by compilation.

## F-771 result

The only available 4.x release of zbus_xml requires quick-xml 0.30. An eframe upgrade large enough to change the AT-SPI dependency also changes core renderer APIs, so it cannot be substituted as a small advisory fix while the UI is frozen. The MIT-licensed upstream zbus_xml 4.0.0 source is kept under `vendor/zbus_xml/` with a narrow compatibility change and [recorded provenance](../../vendor/zbus_xml/PATCHES.md). This preserves the existing AccessKit/AT-SPI dependency and settings. Remove the override once that stack can use zbus_xml 5.2 or newer.

The lockfile removes 0.30.0 and reuses unchanged registry quick-xml 0.42.0 with Serde; quick-xml 0.41.0 remains for its existing consumers. Only the zbus_xml source and XML edge change. The patched source preserves parsing structures and the 1,024-event buffer limit. It adds a conversion for the newer serializer error type and preserves omission of optional attributes so normal serialization and parse-round-trip semantics match the original.

Linux and Windows GNU locked all-target checks pass; the former includes AccessKit and the AT-SPI proc macros parsing their bundled XML. Isolated benign upstream and backport tests passed for the sample parser, parser error on an unsupported argument type and write/read round-trip. No native screen reader or Server Launcher executable was run.

The same RustSec snapshot reports **0 vulnerability entries** after F-770 and F-771, compared with 3 at the baseline. Cargo Audit continues to report 12 unmaintained and 11 unsound advisory warnings. Cargo Deny's default advisory policy continues to report unmaintained Chrono (RUSTSEC-2026-0543) and 8 yanked-version warnings. Nothing was ignored or downgraded. This is not a clean security scan or native compatibility claim.
