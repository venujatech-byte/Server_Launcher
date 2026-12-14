include!("../../../../shared/app/sensors/data_usage.rs");

const LOCAL_INTERFACE_NOTE: &str = if cfg!(windows) {
    "Reported interfaces · some disconnected or virtual interfaces may be omitted"
} else {
    "Local counters · all interfaces, including loopback and virtual"
};
