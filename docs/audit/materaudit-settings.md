# Settings consolidation

## F-300 (maintenance) — share existing Settings rendering

At `2612fe67`, both `src/app/settings.rs` files repeated the Settings pages and administrator modal: 1,141 Linux edition lines and 1,182 Windows edition lines. The real differences were the Windows edition's hardware-sensors authentication wording and its Windows-only Remote Desktop system-key controls. Both remain guarded. Other labels, color values, fonts, radii, spacing and settings behavior stay the same. No controls were removed. The Phase 3 refactor removes 1,136 physical Rust lines; locked Linux workspace and Windows GNU edition checks passed. Pixel equivalence still needs the checklist below.

## Manual visual acceptance

Use the same OS, profile, font, scaling, window size, data and theme before and after. Cover all sidebar tabs, Settings pages, SSH and Remote Files, sensor windows, RDP and VNC viewers, ADB (including the Tauri cockpit), dialogs and narrow layouts. Match connection/hover/focus state. Take screenshots from the existing OS capture tool. Compare pixels with animated indicators and dynamic data masked, not the rest of the layout. Repeat after changing theme and accent on each OS. Record the commit and screen beside every diff. Outside Settings and the new Security/lock surfaces, unexplained visual differences are regressions. No native screenshots were taken in this audit.

## F-400 (Settings only) — responsive navigation

The old Settings page compressed seven labels into a fixed segmented strip. Change only the Settings surface: use a scrollable icon rail beside the existing cards on wide windows, with a scrollable top strip on narrow windows. Keep the existing drawer actions, autosave behavior and color palette. Centralize the Settings tab list and retain keyboard-accessible controls. Locked Linux workspace and Windows GNU edition checks passed; native sizing and keyboard focus order require manual confirmation.

## F-401 (Settings only) — use authenticated backups without changing active storage

The previous Backup panel presents only a readable JSON export. Put verified, no-clobber encrypted export and read-only import preview first, while clearly labeling the legacy JSON controls. The Security tab explicitly distinguishes backup encryption from live storage: app lock and active migration are not enabled. The password fields show only mask data to egui and keep the actual input in zeroizing buffers; leaving the panel discards it. Repeated failed previews have capped retry delays. The existing RDP viewer toggle remains as-is; Settings also selects the default when native RDP clipboard sync is on. No SSH clipboard bridge is enabled automatically. Native GUI, recovery and restore were not run.
