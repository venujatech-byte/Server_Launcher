include!("../../../../shared/app/sensors/cpu.rs");

fn firmware_temperature(_snap: &crate::sensors::SystemSensorsSnapshot) -> Option<f32> {
    None
}
