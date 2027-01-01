#[cfg(windows)]
use std::ptr;
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
const CF_DIB: u32 = 8;
#[cfg(windows)]
const CF_UNICODETEXT: u32 = 13;

#[cfg(windows)]
pub fn sequence_number() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

#[cfg(not(windows))]
pub fn sequence_number() -> u32 {
    0
}

#[cfg(windows)]
fn open_clipboard_retry() -> bool {
    use windows_sys::Win32::System::DataExchange::OpenClipboard;
    for _ in 0..5 {
        if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

#[cfg(windows)]
pub fn has_format(fmt: u32) -> bool {
    unsafe { windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable(fmt) != 0 }
}

#[cfg(windows)]
pub fn read_text() -> Result<String, &'static str> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    if !has_format(CF_UNICODETEXT) {
        return Err("no text");
    }
    if !open_clipboard_retry() {
        return Err("open clipboard failed");
    }
    let res = unsafe {
        let h = GetClipboardData(CF_UNICODETEXT);
        if h.is_null() {
            Err("empty handle")
        } else {
            let size = GlobalSize(h);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() || size < 2 {
                Err("lock failed")
            } else {
                let max_u16 = (size / 2).min(4 * 1024 * 1024);
                let slice = std::slice::from_raw_parts(p, max_u16);
                let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let s = String::from_utf16_lossy(&slice[..len]);
                GlobalUnlock(h);
                Ok(s)
            }
        }
    };
    unsafe { CloseClipboard() };
    res
}

#[cfg(windows)]
pub fn write_text(text: &str) -> Result<(), &'static str> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let bytes = wide.len() * 2;
    if !open_clipboard_retry() {
        return Err("open clipboard failed");
    }
    let res = unsafe {
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if h.is_null() {
            Err("alloc failed")
        } else {
            let dst = GlobalLock(h) as *mut u16;
            if dst.is_null() {
                GlobalFree(h);
                Err("lock failed")
            } else {
                ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                GlobalUnlock(h);
                if SetClipboardData(CF_UNICODETEXT, h).is_null() {
                    GlobalFree(h);
                    Err("set clipboard failed")
                } else {
                    Ok(())
                }
            }
        }
    };
    unsafe { CloseClipboard() };
    res
}

#[cfg(windows)]
pub fn read_dib() -> Result<Vec<u8>, &'static str> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    if !has_format(CF_DIB) {
        return Err("no dib");
    }
    if !open_clipboard_retry() {
        return Err("open clipboard failed");
    }
    let res = unsafe {
        let h = GetClipboardData(CF_DIB);
        if h.is_null() {
            Err("empty handle")
        } else {
            let size = GlobalSize(h);
            if !(40..=trynt_proto::MAX_CLIPBOARD_DIB_BYTES).contains(&size) {
                Err("dib size out of bounds")
            } else {
                let p = GlobalLock(h) as *const u8;
                if p.is_null() {
                    Err("lock failed")
                } else {
                    let v = std::slice::from_raw_parts(p, size).to_vec();
                    GlobalUnlock(h);
                    Ok(v)
                }
            }
        }
    };
    unsafe { CloseClipboard() };
    res
}

#[cfg(windows)]
pub fn write_dib(dib: &[u8]) -> Result<(), &'static str> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

    if dib.len() < 40 || dib.len() > trynt_proto::MAX_CLIPBOARD_DIB_BYTES {
        return Err("invalid dib size");
    }
    if !open_clipboard_retry() {
        return Err("open clipboard failed");
    }
    let res = unsafe {
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, dib.len());
        if h.is_null() {
            Err("alloc failed")
        } else {
            let dst = GlobalLock(h) as *mut u8;
            if dst.is_null() {
                GlobalFree(h);
                Err("lock failed")
            } else {
                ptr::copy_nonoverlapping(dib.as_ptr(), dst, dib.len());
                GlobalUnlock(h);
                if SetClipboardData(CF_DIB, h).is_null() {
                    GlobalFree(h);
                    Err("set clipboard dib failed")
                } else {
                    Ok(())
                }
            }
        }
    };
    unsafe { CloseClipboard() };
    res
}

#[cfg(not(windows))]
pub fn read_text() -> Result<String, &'static str> { Err("unsupported") }
#[cfg(not(windows))]
pub fn write_text(_: &str) -> Result<(), &'static str> { Err("unsupported") }
#[cfg(not(windows))]
pub fn read_dib() -> Result<Vec<u8>, &'static str> { Err("unsupported") }
#[cfg(not(windows))]
pub fn write_dib(_: &[u8]) -> Result<(), &'static str> { Err("unsupported") }
