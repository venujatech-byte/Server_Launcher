include!("../../../shared/remote_desktop/clipboard_sync.rs");

#[cfg(all(test, target_os = "linux"))]
#[path = "clipboard_sync_native_tests.rs"]
mod native_tests;
