use super::{
    credentials::DesktopProtocol,
    input::HostShortcut,
    vnc::{Input, InputHandle},
};
use std::{
    collections::{HashMap, HashSet},
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, HANDLE, LPARAM, LRESULT, WPARAM},
    Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
    System::LibraryLoader::GetModuleHandleW,
    System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
    UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyboardLayout, GetKeyState, ToUnicodeEx},
    UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, IsIconic,
        GetWindowThreadProcessId, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
        TranslateMessage, UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED,
        LLKHF_ALTDOWN, LLKHF_INJECTED, MSG,
        PM_REMOVE, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
    },
};

pub(crate) struct NativeKeyboardCapture {
    stop: Arc<AtomicBool>,
    thread_id: Arc<std::sync::atomic::AtomicU32>,
    ready: Option<mpsc::Receiver<Result<(), String>>>,
    worker: Option<JoinHandle<()>>,
    active: bool,
}

struct HookState {
    input: InputHandle,
    protocol: DesktopProtocol,
    window: usize,
    system_keys: bool,
    release_key: u32,
    shortcuts: mpsc::Sender<HostShortcut>,
    held: HashMap<u32, Input>,
    swallowed: HashSet<u32>,
    released: bool,
    altgr: bool,
    needs_modifier_sync: bool,
    toggles: u8,
}

static CAPTURE: OnceLock<Mutex<Option<Arc<Mutex<HookState>>>>> = OnceLock::new();

impl NativeKeyboardCapture {
    pub(crate) fn start(
        input: InputHandle,
        protocol: DesktopProtocol,
        system_keys: bool,
        shortcuts: mpsc::Sender<HostShortcut>,
        function_key: u8,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let thread_id = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let worker_thread_id = thread_id.clone();
        let (ready, started) = mpsc::sync_channel(1);
        let state = foreground_viewer_window().map(|window| {
            Arc::new(Mutex::new(HookState {
                input,
                protocol,
                window,
                system_keys,
                release_key: 0x6f + u32::from(function_key.clamp(10, 12)),
                shortcuts,
                held: HashMap::new(),
                swallowed: HashSet::new(),
                released: false,
                altgr: false,
                needs_modifier_sync: false,
                toggles: keyboard_toggles(),
            }))
        });
        let worker_state = state.clone();
        let worker = thread::spawn(move || run(worker_state, worker_stop, worker_thread_id, ready));
        Self {
            stop,
            thread_id,
            ready: Some(started),
            worker: Some(worker),
            active: false,
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    pub(crate) fn poll_ready(&mut self) -> Option<Result<(), String>> {
        if self.active && self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            self.active = false;
            return Some(Err("Windows keyboard capture stopped unexpectedly.".into()));
        }
        match self.ready.as_ref()?.try_recv() {
            Ok(result) => {
                self.active = result.is_ok();
                self.ready = None;
                Some(result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.ready = None;
                Some(Err("Windows keyboard capture stopped unexpectedly.".into()))
            }
        }
    }
}

impl Drop for NativeKeyboardCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let thread_id = self.thread_id.load(Ordering::Acquire);
        if thread_id != 0 {
            unsafe { PostThreadMessageW(thread_id, WM_QUIT, 0, 0) };
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(
    state: Option<Arc<Mutex<HookState>>>,
    stop: Arc<AtomicBool>,
    thread_id: Arc<std::sync::atomic::AtomicU32>,
    ready: mpsc::SyncSender<Result<(), String>>,
) {
    let Some(state) = state else {
        let _ = ready.send(Err("The Windows viewer lost focus before keyboard capture could start.".into()));
        return;
    };
    let global = CAPTURE.get_or_init(|| Mutex::new(None));
    {
        let mut current = global.lock().unwrap();
        if current.is_some() {
            let _ = ready.send(Err("Keyboard capture is already active.".into()));
            return;
        }
        *current = Some(state.clone());
    }
    let mut message = MSG::default();
    unsafe { PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_REMOVE) };
    thread_id.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    if stop.load(Ordering::Acquire) {
        global.lock().unwrap().take();
        thread_id.store(0, Ordering::Release);
        return;
    }
    let hook = unsafe {
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), GetModuleHandleW(ptr::null()), 0)
    };
    if hook.is_null() {
        thread_id.store(0, Ordering::Release);
        global.lock().unwrap().take();
        let _ = ready.send(Err(format!(
            "Windows refused keyboard capture (error {}).",
            unsafe { GetLastError() }
        )));
        return;
    }
    {
        let mut state = state.lock().unwrap();
        if state.window != 0 && unsafe { GetForegroundWindow() } as usize == state.window {
            if state.protocol == DesktopProtocol::Rdp {
                state.input.send(Input::RdpKeyboardSync(state.toggles));
            }
            sync_held_modifiers(&mut state);
        }
    }
    if ready.send(Ok(())).is_err() {
        unsafe { UnhookWindowsHookEx(hook) };
        global.lock().unwrap().take();
        thread_id.store(0, Ordering::Release);
        return;
    }

    while !stop.load(Ordering::Acquire) {
        let result = unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    unsafe { UnhookWindowsHookEx(hook) };
    release_held(&mut state.lock().unwrap());
    thread_id.store(0, Ordering::Release);
    let mut current = global.lock().unwrap();
    if current
        .as_ref()
        .is_some_and(|active| Arc::ptr_eq(active, &state))
    {
        current.take();
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code != HC_ACTION as i32 {
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    }
    let Some(global) = CAPTURE.get() else {
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    };
    let Ok(capture) = global.try_lock() else {
        #[cfg(debug_assertions)]
        super::key_trace::count(super::key_trace::Route::Busy);
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    };
    let Some(state) = capture.as_ref().cloned() else {
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    };
    drop(capture);
    let Ok(mut state) = state.try_lock() else {
        #[cfg(debug_assertions)]
        super::key_trace::count(super::key_trace::Route::Busy);
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    };
    let foreground = GetForegroundWindow();
    if foreground.is_null() || foreground as usize != state.window || IsIconic(foreground) != 0 {
        #[cfg(debug_assertions)]
        super::key_trace::count(super::key_trace::Route::Unfocused);
        release_held(&mut state);
        state.needs_modifier_sync = true;
        drop(state);
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    }
    if state.released {
        drop(state);
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    }
    let pressed = match message as u32 {
        WM_KEYDOWN | WM_SYSKEYDOWN => true,
        WM_KEYUP | WM_SYSKEYUP => false,
        _ => {
            drop(state);
            return CallNextHookEx(ptr::null_mut(), code, message, data);
        }
    };
    let key = &*(data as *const KBDLLHOOKSTRUCT);
    if key.flags & LLKHF_INJECTED != 0 {
        drop(state);
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    }
    // Windows may report a synthetic left Ctrl before the physical AltGr event.
    if key.scanCode == 0x21d && matches!(key.vkCode, 0x11 | 0xa2) {
        state.altgr = pressed;
        if state.system_keys {
            return 1;
        }
        drop(state);
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    }
    // Windows emits fake modifier events around some navigation and system keys.
    if key.vkCode == 0xff {
        drop(state);
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    }
    // The hook can see a focus round trip between two viewer frames.
    if std::mem::take(&mut state.needs_modifier_sync) {
        sync_held_modifiers(&mut state);
    }
    const PRINT_SCREEN: u32 = 0x2c;
    if state.system_keys && key.vkCode == PRINT_SCREEN {
        // Windows can report Print Screen as a release without a preceding press.
        if let Some(event) = print_screen_event(state.protocol, key.scanCode) {
            if pressed {
                state.input.send(event.clone());
                state.held.insert(0x137, event);
            } else if let Some(event) = state.held.remove(&0x137) {
                state.input.send(released(event));
            } else {
                state.input.send(event.clone());
                state.input.send(released(event));
            }
        }
        return 1;
    }
    let (scan_code, extended) = physical_key(key.vkCode, key.scanCode, key.flags & LLKHF_EXTENDED != 0);
    let identity = if scan_code == 0 {
        0x1000 | key.vkCode
    } else {
        scan_code | if extended { 0x100 } else { 0 }
    };
    if state.swallowed.contains(&identity) {
        if !pressed {
            state.swallowed.remove(&identity);
        }
        return 1;
    }
    let ctrl = state.held.contains_key(&0x1d) || state.held.contains_key(&0x11d);
    let shift = state.held.contains_key(&0x2a) || state.held.contains_key(&0x36);
    let alt = state.held.contains_key(&0x38) || state.held.contains_key(&0x138);
    let win = state.held.values().any(is_windows_key);
    if state.system_keys && pressed && key.vkCode == state.release_key && ctrl && shift && alt {
        release_held(&mut state);
        state.released = true;
        let _ = state.shortcuts.send(HostShortcut::ReleaseCapture);
        return 1;
    }
    // VNC keeps ordinary typing on the layout-aware window path. RDP takes physical scancodes.
    if !captures_key(
        state.protocol,
        key.vkCode,
        if state.system_keys {
            ctrl || shift || alt || win || key.flags & LLKHF_ALTDOWN != 0
        } else {
            (ctrl || shift) && key.flags & LLKHF_ALTDOWN == 0 && !state.altgr
        },
        state.system_keys,
    ) && !state.held.contains_key(&identity)
    {
        #[cfg(debug_assertions)]
        super::key_trace::count(super::key_trace::Route::Window);
        drop(state);
        return CallNextHookEx(ptr::null_mut(), code, message, data);
    }
    if pressed {
        let Some(mut event) = remote_key(state.protocol, key.vkCode, scan_code, extended, true)
        else {
            #[cfg(debug_assertions)]
            super::key_trace::count(super::key_trace::Route::Unmapped);
            if state.system_keys && win {
                state.swallowed.insert(identity);
                return 1;
            }
            drop(state);
            return CallNextHookEx(ptr::null_mut(), code, message, data);
        };
        if let Input::Key { keysym, .. } = &mut event {
            if identity == 0x138 && state.altgr {
                *keysym = 0xfe03; // ISO_Level3_Shift
            } else if let Some(Input::Key { keysym: previous, .. }) = state.held.get(&identity) {
                *keysym = *previous;
            } else if shift && !alt && !win {
                *keysym = shifted_keysym(*keysym, key, foreground, ctrl);
            }
        }
        state.input.send(event.clone());
        state.held.insert(identity, event);
    } else {
        if let Some(event) = state.held.remove(&identity) {
            state.input.send(released(event));
        } else if !state.system_keys || !matches!(key.vkCode, 0x5b | 0x5c) {
            drop(state);
            return CallNextHookEx(ptr::null_mut(), code, message, data);
        }
    }
    1
}

fn print_screen_event(protocol: DesktopProtocol, scan: u32) -> Option<Input> {
    let sysrq = scan & 0xff == 0x54;
    if sysrq && protocol == DesktopProtocol::Vnc {
        return Some(Input::Key {
            keysym: 0xff15,
            physical_key: None,
            pressed: true,
        });
    }
    remote_key(protocol, 0x2c, if sysrq { 0x54 } else { 0x37 }, !sysrq, true)
}

fn physical_key(vk: u32, scan: u32, extended: bool) -> (u32, bool) {
    match vk {
        0xa0 => (0x2a, false), // Left Shift
        0xa1 => (0x36, false), // Right Shift
        0xa2 => (0x1d, false), // Left Ctrl
        0xa3 => (0x1d, true),  // Right Ctrl
        0xa4 => (0x38, false), // Left Alt
        0xa5 => (0x38, true),  // Right Alt
        0x5b..=0x5d => (vk, true),
        0x90 => (0x45, false), // Num Lock
        _ => (scan & 0xff, extended),
    }
}
fn captures_key(protocol: DesktopProtocol, vk: u32, chord_active: bool, system_keys: bool) -> bool {
    if !system_keys {
        return matches!(vk, 0x10 | 0x11 | 0xa0..=0xa3)
            || (chord_active && !matches!(vk, 0x12 | 0xa4 | 0xa5 | 0x5b | 0x5c | 0x2c));
    }
    protocol == DesktopProtocol::Rdp || chord_active
        || matches!(vk, 0x10..=0x12 | 0x14 | 0x5b..=0x5d | 0x79 | 0xa0..=0xa5)
}

fn shifted_keysym(keysym: u32, key: &KBDLLHOOKSTRUCT, window: windows_sys::Win32::Foundation::HWND, ctrl: bool) -> u32 {
    if ctrl {
        return match keysym {
            0x43 | 0x63 => u32::from(b'c'),
            0x56 | 0x76 => u32::from(b'v'),
            _ => char::from_u32(keysym).map_or(keysym, |ch| u32::from(ch.to_ascii_uppercase())),
        };
    }
    if !(0x20..0x7f).contains(&keysym) {
        return keysym;
    }
    let mut state = [0; 256];
    state[0x10] = 0x80;
    let mut chars = [0; 4];
    let layout = unsafe { GetKeyboardLayout(GetWindowThreadProcessId(window, ptr::null_mut())) };
    // Flag 4 leaves the local dead-key state alone.
    let count = unsafe { ToUnicodeEx(key.vkCode, key.scanCode, state.as_ptr(), chars.as_mut_ptr(), chars.len() as i32, 4, layout) };
    if count == 1 && chars[0] >= 0x20 {
        let code = u32::from(chars[0]);
        return if code <= 0xff { code } else { 0x0100_0000 | code };
    }
    keysym
}

fn sync_held_modifiers(state: &mut HookState) {
    for (vk, scan, extended) in [
        (0xa0, 0x2a, false), (0xa1, 0x36, false), (0xa2, 0x1d, false),
        (0xa3, 0x1d, true), (0xa4, 0x38, false), (0xa5, 0x38, true),
        (0x5b, 0x5b, true), (0x5c, 0x5c, true),
    ] {
        if captures_key(state.protocol, vk, false, state.system_keys)
            && unsafe { GetAsyncKeyState(vk as i32) } < 0
        {
            if let Some(event) = remote_key(state.protocol, vk, scan, extended, true) {
                state.input.send(event.clone());
                state.held.insert(scan | if extended { 0x100 } else { 0 }, event);
            }
        }
    }
}

fn keyboard_toggles() -> u8 {
    // RDP synchronize bits are Scroll Lock, Num Lock, and Caps Lock in that order.
    let mut toggles = 0;
    for (index, vk) in [0x91, 0x90, 0x14].into_iter().enumerate() {
        if unsafe { GetKeyState(vk) } & 1 != 0 {
            toggles |= 1 << index;
        }
    }
    toggles
}

fn is_windows_key(event: &Input) -> bool {
    matches!(
        event,
        Input::RdpKey { scan_code: 0x5b | 0x5c, extended: true, .. }
            | Input::Key { keysym: 0xffeb | 0xffec, .. }
    )
}

fn remote_key(
    protocol: DesktopProtocol,
    virtual_key: u32,
    scan_code: u32,
    extended: bool,
    pressed: bool,
) -> Option<Input> {
    // Use the same Super key packets as the viewer's Send Keys menu.
    if matches!(virtual_key, 0x5b | 0x5c) {
        return Some(Input::Key {
            keysym: if virtual_key == 0x5b { 0xffeb } else { 0xffec },
            physical_key: None,
            pressed,
        });
    }
    match protocol {
        DesktopProtocol::Rdp if scan_code != 0 => Some(Input::RdpKey {
            scan_code: scan_code as u8,
            extended,
            pressed,
        }),
        DesktopProtocol::Vnc => {
            virtual_key_keysym(virtual_key, scan_code, extended).map(|keysym| Input::Key {
                keysym,
                physical_key: None,
                pressed,
            })
        }
        _ => None,
    }
}

pub(crate) fn foreground_is_elevated_above_viewer() -> bool {
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() || process_is_elevated(GetCurrentProcess()) != Some(false) {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == 0 || pid == GetCurrentProcessId() {
            return false;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let elevated = process_is_elevated(process) == Some(true);
        CloseHandle(process);
        elevated
    }
}

unsafe fn process_is_elevated(process: HANDLE) -> Option<bool> {
    let mut token = ptr::null_mut();
    if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
        return None;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    let result = GetTokenInformation(
        token, TokenElevation, (&mut elevation as *mut TOKEN_ELEVATION).cast(),
        std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut size,
    );
    CloseHandle(token);
    (result != 0).then_some(elevation.TokenIsElevated != 0)
}

pub(crate) fn viewer_has_foreground() -> bool {
    foreground_viewer_window().is_some()
}

fn foreground_viewer_window() -> Option<usize> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() || unsafe { IsIconic(window) } != 0 {
        return None;
    }
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process_id) };
    (process_id == unsafe { GetCurrentProcessId() }).then_some(window as usize)
}

fn release_held(state: &mut HookState) {
    for (_, event) in state.held.drain() {
        state.input.send(released(event));
    }
    state.swallowed.clear();
    state.altgr = false;
}

fn released(event: Input) -> Input {
    match event {
        Input::Key {
            keysym,
            physical_key,
            ..
        } => Input::Key {
            keysym,
            physical_key,
            pressed: false,
        },
        Input::RdpKey {
            scan_code,
            extended,
            ..
        } => Input::RdpKey {
            scan_code,
            extended,
            pressed: false,
        },
        other => other,
    }
}

fn virtual_key_keysym(vk: u32, scan_code: u32, extended: bool) -> Option<u32> {
    Some(match vk {
        0x08 => 0xff08,
        0x09 => 0xff09,
        0x0d if extended => 0xff8d,
        0x0d => 0xff0d,
        0x10 if scan_code == 0x36 => 0xffe2,
        0x10 => 0xffe1,
        0x11 if extended => 0xffe4,
        0x11 => 0xffe3,
        0x12 if extended => 0xffea,
        0x12 => 0xffe9,
        0x13 => 0xff13,
        0x14 => 0xffe5,
        0x1b => 0xff1b,
        0x20 => 0x20,
        0x21 => 0xff55,
        0x22 => 0xff56,
        0x23 => 0xff57,
        0x24 => 0xff50,
        0x25 => 0xff51,
        0x26 => 0xff52,
        0x27 => 0xff53,
        0x28 => 0xff54,
        0x2c => 0xff61,
        0x2d => 0xff63,
        0x2e => 0xffff,
        0x30..=0x39 => vk,
        0x41..=0x5a => vk + 0x20,
        0x5b => 0xffeb,
        0x5c => 0xffec,
        0x5d => 0xff67,
        0x60..=0x69 => 0xffb0 + vk - 0x60,
        0x6a => 0xffaa,
        0x6b => 0xffab,
        0x6d => 0xffad,
        0x6e => 0xffae,
        0x6f => 0xffaf,
        0x70..=0x87 => 0xffbd + vk - 0x6f,
        0x90 => 0xff7f,
        0x91 => 0xff14,
        0xa0 => 0xffe1,
        0xa1 => 0xffe2,
        0xa2 => 0xffe3,
        0xa3 => 0xffe4,
        0xa4 => 0xffe9,
        0xa5 => 0xffea,
        0xba => b';' as u32,
        0xbb => b'=' as u32,
        0xbc => b',' as u32,
        0xbd => b'-' as u32,
        0xbe => b'.' as u32,
        0xbf => b'/' as u32,
        0xc0 => b'`' as u32,
        0xdb => b'[' as u32,
        0xdc | 0xe2 => b'\\' as u32,
        0xdd => b']' as u32,
        0xde => b'\'' as u32,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_or_failed_worker_does_not_own_egui_modifiers() {
        use crate::remote_desktop::input::Capture;
        use egui::{Modifiers, Rect};
        for success in [false, true] {
            let (ready, rx) = mpsc::sync_channel(1);
            let mut hook = NativeKeyboardCapture {
                stop: Arc::default(), thread_id: Arc::default(),
                ready: Some(rx), worker: None, active: false,
            };
            assert!(hook.poll_ready().is_none());
            let mut egui = Capture::new(false, false);
            egui.set_native_modifiers(hook.is_active(), |_| {});
            let mut sent = Vec::new();
            egui.events(&[], Modifiers { ctrl: true, ..Modifiers::NONE }, true,
                Rect::NOTHING, Rect::NOTHING, [0, 0], None, |event| sent.push(event));
            assert!(matches!(sent.as_slice(), [Input::Key { keysym: 0xffe3, pressed: true, .. }]));
            ready.send(if success { Ok(()) } else { Err("failed".into()) }).unwrap();
            assert_eq!(hook.poll_ready().unwrap().is_ok(), success);
            assert_eq!(hook.is_active(), success);
        }
    }

    #[test]
    fn plain_typing_has_one_route_and_preserves_press_and_release() {
        use ironrdp::pdu::input::fast_path::{FastPathInputEvent, KeyboardFlags};
        for system_keys in [true, false] {
            assert_eq!(captures_key(DesktopProtocol::Rdp, 0x41, false, system_keys), system_keys);
            assert!(!captures_key(DesktopProtocol::Vnc, 0x41, false, system_keys));
        }
        let mut encoder = crate::remote_desktop::rdp_input::Encoder::default();
        let mut packets = Vec::new();
        for pressed in [true, false] {
            let event = remote_key(DesktopProtocol::Rdp, 0x41, 0x1e, false, pressed).unwrap();
            encoder.encode(event, &mut packets);
            assert!(matches!(remote_key(DesktopProtocol::Vnc, 0x41, 0x1e, false, pressed),
                Some(Input::Key { keysym: 0x61, pressed: state, .. }) if state == pressed));
        }
        assert_eq!(packets, [
            FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x1e),
            FastPathInputEvent::KeyboardEvent(KeyboardFlags::RELEASE, 0x1e),
        ]);
    }

    #[test]
    fn logo_keys_match_the_viewer_send_keys_path() {
        for protocol in [DesktopProtocol::Rdp, DesktopProtocol::Vnc] {
            assert!(matches!(remote_key(protocol, 0x5b, 0x5b, true, true),
                Some(Input::Key { keysym: 0xffeb, physical_key: None, pressed: true })));
            assert!(matches!(remote_key(protocol, 0x5c, 0x5c, true, false),
                Some(Input::Key { keysym: 0xffec, physical_key: None, pressed: false })));
        }
    }

    #[test]
    fn menu_key_matches_each_protocol_on_press_and_release() {
        for pressed in [true, false] {
            assert!(matches!(
                remote_key(DesktopProtocol::Rdp, 0x5d, 0x5d, true, pressed),
                Some(Input::RdpKey { scan_code: 0x5d, extended: true, pressed: value })
                    if value == pressed
            ));
            assert!(matches!(
                remote_key(DesktopProtocol::Vnc, 0x5d, 0x5d, true, pressed),
                Some(Input::Key { keysym: 0xff67, pressed: value, .. }) if value == pressed
            ));
        }
    }

    #[test]
    fn print_screen_preserves_the_sysrq_variant() {
        assert!(matches!(print_screen_event(DesktopProtocol::Rdp, 0x54),
            Some(Input::RdpKey { scan_code: 0x54, extended: false, pressed: true })));
        assert!(matches!(print_screen_event(DesktopProtocol::Rdp, 0x37),
            Some(Input::RdpKey { scan_code: 0x37, extended: true, pressed: true })));
        assert!(matches!(print_screen_event(DesktopProtocol::Vnc, 0x54),
            Some(Input::Key { keysym: 0xff15, .. })));
    }

    #[test]
    fn modifier_identity_is_consistent_for_press_and_release() {
        assert_eq!(physical_key(0xa1, 0x236, true), (0x36, false));
        assert_eq!(physical_key(0xa3, 0, false), (0x1d, true));
        assert_eq!(physical_key(0x5b, 0, false), (0x5b, true));
        assert_eq!(physical_key(0x5d, 0, false), (0x5d, true));
    }

    #[test]
    fn ordinary_typing_only_uses_the_hook_during_a_native_chord() {
        assert!(captures_key(DesktopProtocol::Rdp, 0xa2, false, false));
        assert!(captures_key(DesktopProtocol::Vnc, 0x56, true, false));
        assert!(!captures_key(DesktopProtocol::Rdp, 0x5b, true, false));
        assert!(!captures_key(DesktopProtocol::Vnc, 0x41, false, true));
        assert!(captures_key(DesktopProtocol::Vnc, 0x11, false, true));
        assert!(captures_key(DesktopProtocol::Vnc, 0xa3, false, true));
        assert!(captures_key(DesktopProtocol::Vnc, 0x5b, false, true));
        assert!(captures_key(DesktopProtocol::Vnc, 0x5d, false, true));
        assert!(captures_key(DesktopProtocol::Vnc, 0x41, true, true));
        assert!(captures_key(DesktopProtocol::Vnc, 0x79, false, true));
        assert!(captures_key(DesktopProtocol::Rdp, 0x41, false, true));
    }

    #[test]
    fn maps_common_windows_keys_to_vnc_keysyms() {
        assert_eq!(virtual_key_keysym(0x41, 0x1e, false), Some(b'a' as u32));
        assert_eq!(virtual_key_keysym(0x09, 0x0f, false), Some(0xff09));
        assert_eq!(virtual_key_keysym(0x5b, 0x5b, true), Some(0xffeb));
        assert_eq!(virtual_key_keysym(0x25, 0x4b, true), Some(0xff51));
        assert_eq!(virtual_key_keysym(0x10, 0x36, false), Some(0xffe2));
        assert_eq!(virtual_key_keysym(0x2c, 0x37, true), Some(0xff61));
    }

    #[test]
    fn ctrl_shift_clipboard_chords_match_the_send_keys_menu() {
        let event = KBDLLHOOKSTRUCT::default();
        for (plain, expected) in [(b'c', b'c'), (b'v', b'v'), (b'a', b'A')] {
            assert_eq!(
                shifted_keysym(u32::from(plain), &event, ptr::null_mut(), true),
                u32::from(expected),
            );
        }
    }
}
