#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, RECT};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::HFONT;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

#[cfg(windows)]
static APP_ICO_BYTES: &[u8] = include_bytes!("../assets/app.ico");

#[cfg(windows)]
pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[cfg(windows)]
pub fn from_wide_buf(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[cfg(windows)]
pub fn is_dark_mode() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = to_wide("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut size: u32 = 4;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    rc == 0 && data == 0
}

#[cfg(windows)]
pub fn load_app_icon(size: i32) -> HICON {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW,
        LoadImageW,
    };

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let h = LoadImageW(
            hinst,
            std::ptr::without_provenance::<u16>(1),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        );
        if !h.is_null() {
            return h as HICON;
        }
        // Fallback: parse embedded ICO directory directly.
        if APP_ICO_BYTES.len() >= 22 {
            let count = u16::from_le_bytes([APP_ICO_BYTES[4], APP_ICO_BYTES[5]]) as usize;
            let mut best: Option<(usize, usize)> = None;
            let mut best_diff = i32::MAX;
            for i in 0..count {
                let off = 6 + i * 16;
                if off + 16 > APP_ICO_BYTES.len() {
                    break;
                }
                let w = if APP_ICO_BYTES[off] == 0 {
                    256
                } else {
                    APP_ICO_BYTES[off] as i32
                };
                let sz = u32::from_le_bytes([
                    APP_ICO_BYTES[off + 8],
                    APP_ICO_BYTES[off + 9],
                    APP_ICO_BYTES[off + 10],
                    APP_ICO_BYTES[off + 11],
                ]) as usize;
                let data_off = u32::from_le_bytes([
                    APP_ICO_BYTES[off + 12],
                    APP_ICO_BYTES[off + 13],
                    APP_ICO_BYTES[off + 14],
                    APP_ICO_BYTES[off + 15],
                ]) as usize;
                if data_off + sz <= APP_ICO_BYTES.len() {
                    let diff = (w - size).abs();
                    if diff < best_diff {
                        best_diff = diff;
                        best = Some((data_off, sz));
                    }
                }
            }
            if let Some((data_off, sz)) = best {
                let ic = CreateIconFromResourceEx(
                    APP_ICO_BYTES[data_off..data_off + sz].as_ptr(),
                    sz as u32,
                    1,
                    0x0003_0000,
                    size,
                    size,
                    LR_DEFAULTCOLOR,
                );
                if !ic.is_null() {
                    return ic;
                }
            }
        }
        LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
    }
}

#[cfg(windows)]
pub fn create_ui_font(face: &str, height_px: i32, bold: bool) -> HFONT {
    use windows_sys::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
        FW_NORMAL, FW_SEMIBOLD, OUT_DEFAULT_PRECIS,
    };
    let mut name = [0u16; 32];
    for (dst, src) in name.iter_mut().zip(face.encode_utf16()) {
        *dst = src;
    }
    unsafe {
        CreateFontW(
            -height_px,
            0,
            0,
            0,
            if bold { FW_SEMIBOLD as i32 } else { FW_NORMAL as i32 },
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            OUT_DEFAULT_PRECIS.into(),
            CLIP_DEFAULT_PRECIS.into(),
            CLEARTYPE_QUALITY.into(),
            DEFAULT_PITCH.into(),
            name.as_ptr(),
        )
    }
}

#[cfg(windows)]
pub fn apply_window_branding(hwnd: HWND, title: &str) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, SendMessageW, SetWindowTextW, WM_SETICON,
    };

    let dark: i32 = if is_dark_mode() { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let w = to_wide(title);
        SetWindowTextW(hwnd, w.as_ptr());
        let small = load_app_icon(16);
        let big = load_app_icon(32);
        if !small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
        }
        if !big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
        }
    }
}

#[cfg(windows)]
pub fn get_window_rect(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetWindowRect(hwnd, &mut r) } != 0 {
        Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
    } else {
        None
    }
}

#[cfg(windows)]
pub fn get_client_size(hwnd: HWND) -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetClientRect(hwnd, &mut r) } != 0 {
        let w = (r.right - r.left).max(0) as u32;
        let h = (r.bottom - r.top).max(0) as u32;
        if w >= 320 && h >= 240 {
            return Some((w, h));
        }
    }
    None
}
