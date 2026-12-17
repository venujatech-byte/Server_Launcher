# Shared sensor pages

## F-301 (maintenance) — remove duplicate RAM and Wi-Fi rendering

The two editions' `src/app/sensors/{ram,wifi}.rs` at `2612fe67` have identical syntax tokens, including comments and literal bytes, after excluding the Windows-only hardware-access card and Location permissions notice and normalizing formatting/trailing separators. Retain those two behaviors at their original insertion points using native shims and share the rest. No visual values, identifiers, handlers, or telemetry changed. Use the Settings audit's manual visual checklist with local and remote sensors on both OSes; native screen pixels were not tested here.
