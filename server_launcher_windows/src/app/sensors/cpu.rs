include!("../../../../shared/app/sensors/cpu.rs");

fn firmware_temperature(snap: &crate::sensors::SystemSensorsSnapshot) -> Option<f32> {
    snap.hottest_windows_acpi_zone()
}
