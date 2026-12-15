include!("../../../shared/remote_desktop/clipboard_sync.rs");

#[cfg(windows)]
pub(super) fn write_windows_image(
    image: &ClipboardImage,
    saved_path: Option<&std::path::Path>,
) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData},
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        },
        UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
    };
    use std::{io, ptr};

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const CF_HDROP: u32 = 15;
    let limit = super::clipboard_image::MAX_BYTES;
    let dib = super::clipboard_image::encode_dib_with_limit(image, limit)?;
    let file = saved_path.map(screenshot_file_drop).transpose().map_err(|error| error.to_string())?;
    let png_format = unsafe { RegisterClipboardFormatW(windows_sys::w!("PNG")) };
    let mut formats = Vec::with_capacity(4);
    if png_format != 0 {
        let png = match saved_path {
            Some(path) => std::fs::read(path).ok(),
            None => super::vnc_clipboard::encode_png(image, limit, limit + 1024 * 1024).ok(),
        };
        if let Some(png) = png {
            formats.push((png_format, png));
        }
    }
    if image.rgba.chunks_exact(4).any(|pixel| pixel[3] != 255) {
        let dibv5 = super::clipboard_image::encode_dibv5_with_limit(image, limit)?;
        formats.push((CF_DIBV5, dibv5));
    }
    formats.push((CF_DIB, dib));
    if let Some(file) = file {
        formats.push((CF_HDROP, file));
    }
    // The worker owns this HWND even if the user switches to the paste destination during PNG encoding.
    unsafe {
        let owner = CreateWindowExW(0, windows_sys::w!("STATIC"), ptr::null(), 0, 0, 0, 0, 0,
            HWND_MESSAGE, ptr::null_mut(), ptr::null_mut(), ptr::null());
        if owner.is_null() {
            return Err(io::Error::last_os_error().to_string());
        }
        let result = (|| {
            for attempt in 0..10 {
                if OpenClipboard(owner) != 0 {
                    break;
                }
                if attempt == 9 {
                    return Err(io::Error::last_os_error());
                }
                thread::sleep(Duration::from_millis(25));
            }
            let result = (|| {
                if EmptyClipboard() == 0 {
                    return Err(io::Error::last_os_error());
                }
                for (format, bytes) in formats {
                    let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
                    if handle.is_null() {
                        return Err(io::Error::last_os_error());
                    }
                    let data = GlobalLock(handle).cast::<u8>();
                    if !data.is_null() {
                        ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
                        GlobalUnlock(handle);
                        if !SetClipboardData(format, handle).is_null() {
                            continue; // Windows now owns this block.
                        }
                    }
                    let error = io::Error::last_os_error();
                    GlobalFree(handle);
                    return Err(error);
                }
                Ok(())
            })();
            CloseClipboard();
            result
        })();
        DestroyWindow(owner);
        result.map_err(|error| error.to_string())
    }
}

#[cfg(windows)]
fn screenshot_file_drop(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    // DROPFILES followed by a double-NUL-terminated list of UTF-16 paths.
    let mut bytes = vec![0; 20];
    bytes[..4].copy_from_slice(&20_u32.to_le_bytes());
    bytes[16] = 1;
    for unit in std::path::absolute(path)?.as_os_str().encode_wide().chain([0, 0]) {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(bytes)
}
#[cfg(windows)]
fn read_windows_dib(limit: usize) -> Result<Option<ClipboardImage>, String> {
    use windows_sys::Win32::System::{
        DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    };

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    // Windows owns the handles and their storage while the clipboard is open.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("The Windows clipboard is busy.".into());
        }
        let mut result = Ok(None);
        for format in [CF_DIBV5, CF_DIB] {
            if IsClipboardFormatAvailable(format) == 0 {
                continue;
            }
            let handle = GetClipboardData(format);
            if handle.is_null() {
                continue;
            }
            let len = GlobalSize(handle);
            if len > limit {
                result = Err("The copied image exceeds the configured size limit.".into());
                continue;
            }
            let data = GlobalLock(handle).cast::<u8>();
            if data.is_null() {
                continue;
            }
            result = super::clipboard_image::decode_dib_with_limit(
                std::slice::from_raw_parts(data, len), limit,
            ).map(Some).map_err(str::to_owned);
            GlobalUnlock(handle);
            if result.is_ok() {
                break;
            }
        }
        CloseClipboard();
        result
    }
}
