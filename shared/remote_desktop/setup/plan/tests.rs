#[cfg(test)]
mod tests {
    use super::*;

    fn verified_ubuntu() -> ServiceInventoryReport {
        ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            os_version: Some("24.04".into()),
            init_system: Some(InitSystem::Systemd),
            package_manager: Some("apt".into()),
            package_scan_complete: Some(true),
            rdp: super::super::model::ServiceInventory {
                installed: Some(true),
                listener_scan_complete: true,
                configured_loopback: Some(true),
                manual_process: Some(false),
                unit_present: Some(true),
                unit_active: Some(false),
                unit_enabled: Some(false),
                ..Default::default()
            },
            xrdp_sesman_unit_present: Some(true),
            xrdp_sesman_unit_active: Some(false),
            xrdp_sesman_unit_enabled: Some(false),
            ..Default::default()
        }
    }

    include!("tests/session.rs");
    include!("tests/desktop.rs");
    include!("tests/repositories.rs");
    include!("tests/vnc.rs");
    include!("tests/xrdp.rs");
    include!("tests/platforms.rs");
}
