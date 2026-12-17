use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn GetProcessTimes(
        handle: *mut c_void,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
    fn TerminateProcess(handle: *mut c_void, exit_code: u32) -> i32;
}

const QUERY: u32 = 0x1000;
const TERMINATE: u32 = 0x0001;

fn open(pid: u32, access: u32) -> Result<OwnedHandle, String> {
    let handle = unsafe { OpenProcess(access, 0, pid) };
    if handle.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn creation(handle: &OwnedHandle) -> Result<u64, String> {
    let (mut start, mut exit, mut kernel, mut user) = (
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
    );
    let ok = unsafe {
        GetProcessTimes(
            handle.as_raw_handle(),
            &mut start,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(((start.high as u64) << 32) | start.low as u64)
}

pub(crate) fn start_marker(pid: u32) -> Option<u64> {
    creation(&open(pid, QUERY).ok()?).ok()
}

pub(crate) fn graceful_stop(pid: u32, expected: Option<u64>) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let expected = expected.ok_or("Process identity is unavailable; refresh the list")?;
    let handle = open(pid, QUERY)?;
    if creation(&handle)? != expected {
        return Err("Process changed or exited; refresh the list".into());
    }
    // Keep the handle open until taskkill exits so Windows cannot reuse the PID.
    let result = std::process::Command::new("taskkill.exe")
        .args(["/PID", &pid.to_string()])
        .creation_flags(0x08000000)
        .output();
    drop(handle);
    let output = result.map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    Err(if detail.is_empty() {
        "taskkill failed".into()
    } else {
        detail.into()
    })
}

pub(crate) fn force_stop(pid: u32, expected: Option<u64>) -> Result<(), String> {
    let expected = expected.ok_or("Process identity is unavailable; refresh the list")?;
    let handle = open(pid, QUERY | TERMINATE)?;
    if creation(&handle)? != expected {
        return Err("Process changed or exited; refresh the list".into());
    }
    if unsafe { TerminateProcess(handle.as_raw_handle(), 1) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}
