use super::{
    actions::stream_command_status,
    install::valid_package,
    model::AppsEvent,
};
use eframe::egui;
use std::{
    io::{self, Read, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};
use windows_sys::Win32::{
    System::{
        Console::{AllocConsole, GenerateConsoleCtrlEvent, GetConsoleWindow, CTRL_BREAK_EVENT},
        Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW},
    },
    UI::WindowsAndMessaging::{ShowWindow, SW_HIDE},
};

pub(super) fn install(
    package: &str,
    cancel: mpsc::Receiver<()>,
    tx: &mpsc::Sender<AppsEvent>,
    ctx: &egui::Context,
) -> Result<(bool, bool), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let status = stream_command_status(
        Command::new(exe)
            .creation_flags(CREATE_NO_WINDOW)
            .args(["--winget-job", package])
            .stdin(Stdio::piped()),
        tx,
        ctx,
        |child| {
            let mut input = child.stdin.take().expect("WinGet job has piped stdin");
            thread::spawn(move || {
                if cancel.recv().is_ok() {
                    let _ = input.write_all(b"c");
                }
            });
        },
    )?;
    // WinGet reports a handled console cancellation as E_ABORT.
    Ok((
        status.success(),
        status.code() == Some(0x80004004_u32 as i32),
    ))
}

pub(crate) fn run() -> ! {
    match run_install() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("WinGet job: {error}");
            std::process::exit(1);
        }
    }
}

fn run_install() -> io::Result<i32> {
    let package = std::env::args_os()
        .nth(2)
        .and_then(|id| id.into_string().ok())
        .filter(|id| valid_package(id))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid package ID"))?;
    // Keep WinGet's console control events isolated from the launcher and other jobs.
    unsafe {
        if AllocConsole() == 0 {
            return Err(io::Error::last_os_error());
        }
        ShowWindow(GetConsoleWindow(), SW_HIDE);
    }
    let mut child = Command::new("winget.exe")
        .creation_flags(CREATE_NEW_PROCESS_GROUP)
        .args([
            "install",
            "--source",
            "winget",
            "--exact",
            "--disable-interactivity",
            "--id",
            &package,
        ])
        .stdin(Stdio::null())
        .spawn()?;
    let group = child.id();
    thread::spawn(move || {
        let mut command = [0];
        if io::stdin().read_exact(&mut command).is_ok()
            && command == [b'c']
            && unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, group) } == 0
        {
            eprintln!(
                "Could not signal WinGet to cancel: {}",
                io::Error::last_os_error()
            );
        }
    });
    Ok(child.wait()?.code().unwrap_or(1))
}
