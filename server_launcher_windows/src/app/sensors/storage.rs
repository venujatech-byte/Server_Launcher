const DEVICE_PREFIX: &str = if cfg!(windows) { "" } else { "/dev/" };

include!("../../../../shared/app/sensors/storage.rs");
