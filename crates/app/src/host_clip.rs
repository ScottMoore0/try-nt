#[cfg(windows)]
use std::ptr;
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
const CF_DIB: u32 = 8;
#[cfg(windows)]
const CF_UNICODETEXT: u32 = 13;

#[cfg(windows)]
const PRIVACY_PRESENCE: &[&str] = &[
    "ExcludeClipboardContentFromMonitorProcessing",
    "Clipboard Viewer Ignore",
];
#[cfg(windows)]
const PRIVACY_DWORD_FLAGS: &[&str] = &[
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
];

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyDecision {
    Shareable,
    Rejected,
    Retry,
}

#[cfg(windows)]
pub struct HostClipboard {
    presence_ids: Vec<u32>,
    flag_ids: Vec<u32>,
    last_seq: u32,
    last_hash: String,
}

#[cfg(windows)]
impl HostClipboard {
    pub fn new() -> Self {
        use windows_sys::Win32::System::DataExchange::{
            GetClipboardSequenceNumber, RegisterClipboardFormatW,
        };
        let presence_ids = PRIVACY_PRESENCE
            .iter()
            .map(|n| unsafe { RegisterClipboardFormatW(crate::titlebar::to_wide(n).as_ptr()) })
            .filter(|&id| id != 0)
            .collect();
        let flag_ids = PRIVACY_DWORD_FLAGS
            .iter()
            .map(|n| unsafe { RegisterClipboardFormatW(crate::titlebar::to_wide(n).as_ptr()) })
            .filter(|&id| id != 0)
            .collect();
        Self {
            presence_ids,
            flag_ids,
            last_seq: unsafe { GetClipboardSequenceNumber() },
            last_hash: String::new(),
        }
    }

    fn privacy_check(&self) -> PrivacyDecision {
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable,
        };
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

        for &id in &self.presence_ids {
            if unsafe { IsClipboardFormatAvailable(id) } != 0 {
                return PrivacyDecision::Rejected;
            }
        }
        for &id in &self.flag_ids {
            if unsafe { IsClipboardFormatAvailable(id) } == 0 {
                continue;
            }
            if !open_clipboard_retry() {
                return PrivacyDecision::Retry;
            }
            let allowed = unsafe {
                let h = GetClipboardData(id);
                if h.is_null() {
                    false
                } else {
                    let sz = GlobalSize(h);
                    let p = GlobalLock(h) as *const u8;
                    let ok = if !p.is_null() && (4..=64).contains(&sz) {
                        let b = std::slice::from_raw_parts(p, 4);
                        u32::from_le_bytes([b[0], b[1], b[2], b[3]]) != 0
                    } else {
                        false
                    };
                    if !p.is_null() {
                        GlobalUnlock(h);
                    }
                    ok
                }
            };
            unsafe { CloseClipboard() };
            if !allowed {
                return PrivacyDecision::Rejected;
            }
        }
        PrivacyDecision::Shareable
    }

    pub fn poll_outbound(&mut self) -> Option<trynt_proto::Message> {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD as B64;
        use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;

        let seq = unsafe { GetClipboardSequenceNumber() };
        if seq == self.last_seq {
            return None;
        }
        match self.privacy_check() {
            PrivacyDecision::Retry => return None,
            PrivacyDecision::Rejected => {
                self.last_seq = seq;
                return None;
            }
            PrivacyDecision::Shareable => {}
        }
        self.last_seq = seq;

        if let Some(text) = read_host_text() {
            let hash = trynt_proto::sha256_hex(text.as_bytes());
            if hash != self.last_hash {
                self.last_hash = hash.clone();
                return Some(trynt_proto::Message::ClipText {
                    text,
                    hash,
                    seq: seq as u64,
                });
            }
        } else if let Some(dib) = read_host_dib()
            && let Ok((png_bytes, width, height)) = trynt_proto::dib_to_png(&dib) {
                let hash = trynt_proto::sha256_hex(&png_bytes);
                if hash != self.last_hash {
                    self.last_hash = hash.clone();
                    return Some(trynt_proto::Message::ClipImage {
                        png_b64: B64.encode(&png_bytes),
                        hash,
                        width,
                        height,
                        seq: seq as u64,
                    });
                }
            }
        None
    }

    pub fn apply_inbound_text(&mut self, text: &str, hash: String) {
        self.last_hash = hash;
        write_host_text(text);
        self.last_seq = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    }

    pub fn apply_inbound_png(&mut self, png_bytes: &[u8], hash: String) {
        if let Ok((dib, _, _)) = trynt_proto::png_to_dib(png_bytes) {
            self.last_hash = hash;
            write_host_dib(&dib);
            self.last_seq = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
        }
    }
}

#[cfg(windows)]
fn open_clipboard_retry() -> bool {
    use windows_sys::Win32::System::DataExchange::OpenClipboard;
    for _ in 0..5 {
        if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[cfg(windows)]
fn read_host_text() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0 || !open_clipboard_retry() {
        return None;
    }
    let out = unsafe {
        let h = GetClipboardData(CF_UNICODETEXT);
        if h.is_null() {
            None
        } else {
            let sz = GlobalSize(h);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() || sz < 2 {
                None
            } else {
                let slice = std::slice::from_raw_parts(p, (sz / 2).min(4 * 1024 * 1024));
                let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let s = String::from_utf16_lossy(&slice[..len]);
                GlobalUnlock(h);
                Some(s)
            }
        }
    };
    unsafe { CloseClipboard() };
    out
}

#[cfg(windows)]
fn write_host_text(text: &str) {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

    let wide = crate::titlebar::to_wide(text);
    if !open_clipboard_retry() {
        return;
    }
    unsafe {
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        if !h.is_null() {
            let dst = GlobalLock(h) as *mut u16;
            if !dst.is_null() {
                ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                GlobalUnlock(h);
                if SetClipboardData(CF_UNICODETEXT, h).is_null() {
                    GlobalFree(h);
                }
            } else {
                GlobalFree(h);
            }
        }
        CloseClipboard();
    }
}

#[cfg(windows)]
fn read_host_dib() -> Option<Vec<u8>> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    if unsafe { IsClipboardFormatAvailable(CF_DIB) } == 0 || !open_clipboard_retry() {
        return None;
    }
    let out = unsafe {
        let h = GetClipboardData(CF_DIB);
        if h.is_null() {
            None
        } else {
            let sz = GlobalSize(h);
            if !(40..=trynt_proto::MAX_CLIPBOARD_DIB_BYTES).contains(&sz) {
                None
            } else {
                let p = GlobalLock(h) as *const u8;
                if p.is_null() {
                    None
                } else {
                    let v = std::slice::from_raw_parts(p, sz).to_vec();
                    GlobalUnlock(h);
                    Some(v)
                }
            }
        }
    };
    unsafe { CloseClipboard() };
    out
}

#[cfg(windows)]
fn write_host_dib(dib: &[u8]) {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

    if dib.len() < 40 || dib.len() > trynt_proto::MAX_CLIPBOARD_DIB_BYTES || !open_clipboard_retry() {
        return;
    }
    unsafe {
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, dib.len());
        if !h.is_null() {
            let dst = GlobalLock(h) as *mut u8;
            if !dst.is_null() {
                ptr::copy_nonoverlapping(dib.as_ptr(), dst, dib.len());
                GlobalUnlock(h);
                if SetClipboardData(CF_DIB, h).is_null() {
                    GlobalFree(h);
                }
            } else {
                GlobalFree(h);
            }
        }
        CloseClipboard();
    }
}
