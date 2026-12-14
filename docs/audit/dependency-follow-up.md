# Dependency advisory follow-up

Baseline: `d92ed081`, RustSec database `65a1036c9`. No vulnerable payloads were exercised.

- **F-770:** [RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html) requires `rsa >= 0.10.0`. Both editions' locked IronRDP connector and gateway depend on SSPI 0.23, which with Picky and Winscard pins `rsa = 0.10.0-rc.18`. [IronRDP #2699](https://github.com/Devolutions/IronRDP/pull/2699) updates the connector and gateway together to SSPI 0.24 and Picky rc.31, permitting the stable RSA release without disabling features.
- **F-771:** [RUSTSEC-2026-0194](https://rustsec.org/advisories/RUSTSEC-2026-0194.html) and [RUSTSEC-2026-0195](https://rustsec.org/advisories/RUSTSEC-2026-0195.html) require `quick-xml >= 0.41.0`. The older separate 0.30.0 instance comes from eframe 0.29 → AccessKit → AT-SPI → zbus-lockstep 0.4 → zbus_xml 4.0.0. Updating the already patched 0.41/0.42 instances would not remove this one.

## F-770 result

The new IronRDP revision is `64e7e5af293e117e352512a9243f2941d90226b9` in both manifests; all existing features remain selected. The coordinated lock update uses SSPI 0.24.0, Picky 7.0.0-rc.31, Winscard 0.5.0 and RSA 0.10.0. SSPI also moves the compatible Rustls minimum from 0.23.46 to 0.23.48, resolving 0.23.49. The old Reqwest 0.12 dependency drops out; Reqwest 0.13 and its platform-verifier dependencies remain. No lockfile entries were edited by hand.

Locked Linux and Windows GNU all-target checks passed. The updated Rustls ring and IronRDP audio compatibility APIs emit deprecation warnings; this change does not select a different TLS provider or audio mode. The same Cargo Audit database sees two vulnerability advisories after this commit, down from three. Existing non-vulnerability advisory categories remain. Native direct/NLA, smart card, Gateway (with and without MFA), graphics and audio behavior are not verified by compilation.
