# Local compatibility patch

Upstream: [zbus_xml 4.0.0](https://crates.io/crates/zbus_xml/4.0.0), [source revision](https://github.com/z-galaxy/zbus/tree/25876f399b068749c337374505c35e92dc9e5872/zbus_xml), MIT license; see LICENSE-MIT and `.cargo_vcs_info.json`.

Changes: resolve the published quick-xml 0.42 release instead of the affected 0.30 series, keep Serde's serialization and overlapped-lists support, and accommodate the separate serialization error type. Keep omitting absent optional attributes as in 0.30; otherwise the new formatter writes empty values, and enum attributes such as direction no longer round-trip. The original introspection structures, parser paths, and 1,024-event buffering limit are unchanged. The upstream tests and sample data are retained, with a round-trip assertion added. The normalization header on the registry Cargo.toml was removed after editing the dependency.

Review future zbus_xml advisories explicitly while the local override exists: registry-source advisory tools may not match a vendored crate. Remove this entire directory and the workspace patch when migrating the accessibility stack to one that uses zbus_xml 5.2 or newer. Retain AccessKit and verify keyboard focus and screen-reader navigation on Linux and Windows for the migration.
