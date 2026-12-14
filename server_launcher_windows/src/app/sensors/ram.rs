include!("../../../../shared/app/sensors/ram.rs");

fn platform_hardware_access(app: &mut LauncherApp, ui: &mut Ui, host_id: Option<&str>) {
    app.render_sensor_hardware_access(ui, host_id);
}
