#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};

#[cfg(windows)]
static CURTAIN_ACTIVE: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static HIDDEN_QEMU_HWND: AtomicIsize = AtomicIsize::new(0);
#[cfg(windows)]
static SPLASH_HWND: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
pub fn is_active() -> bool {
    CURTAIN_ACTIVE.load(Ordering::SeqCst)
}

#[cfg(windows)]
pub fn start_splash(status_text: &str) {
    use windows_sys::Win32::Graphics::Gdi::COLOR_BTNFACE;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, GetSystemMetrics, RegisterClassW, SM_CXSCREEN,
        SM_CYSCREEN, SW_SHOW, SendMessageW, ShowWindow, WM_SETFONT, WNDCLASSW,
        WS_CAPTION, WS_CHILD, WS_EX_TOPMOST, WS_SYSMENU, WS_VISIBLE,
    };
    const SS_CENTER: u32 = 0x0001;

    CURTAIN_ACTIVE.store(true, Ordering::SeqCst);
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let cls = crate::titlebar::to_wide("TryNT_BootCurtain");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(splash_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: crate::titlebar::load_app_icon(32),
        hCursor: std::ptr::null_mut(),
        hbrBackground: (COLOR_BTNFACE + 1) as _,
        lpszMenuName: std::ptr::null(),
        lpszClassName: cls.as_ptr(),
    };
    unsafe { RegisterClassW(&wc) };

    let w = 440;
    let h = 150;
    let x = (unsafe { GetSystemMetrics(SM_CXSCREEN) } - w) / 2;
    let y = (unsafe { GetSystemMetrics(SM_CYSCREEN) } - h) / 2;
    let title = crate::titlebar::to_wide("Try NT");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            cls.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x.max(0),
            y.max(0),
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if !hwnd.is_null() {
        SPLASH_HWND.store(hwnd as isize, Ordering::SeqCst);
        crate::titlebar::apply_window_branding(hwnd, "Try NT");
        let static_cls = crate::titlebar::to_wide("STATIC");
        let txt = crate::titlebar::to_wide(status_text);
        let lbl = unsafe {
            CreateWindowExW(
                0,
                static_cls.as_ptr(),
                txt.as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_CENTER,
                20,
                44,
                384,
                36,
                hwnd,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            )
        };
        unsafe {
            let font = crate::titlebar::create_ui_font("Segoe UI", 16, true);
            SendMessageW(lbl, WM_SETFONT, font as WPARAM, 1);
            ShowWindow(hwnd, SW_SHOW);
        }
    }
    let _ = DefWindowProcW;
}

#[cfg(windows)]
unsafe extern "system" fn splash_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Hides QEMU's SDL window via empty `SetWindowRgn` + `WS_EX_TOOLWINDOW` (never `WS_EX_LAYERED` due to AMD OpenGL #358).
#[cfg(windows)]
pub fn cloak_qemu_window(hwnd: HWND) {
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    if !CURTAIN_ACTIVE.load(Ordering::SeqCst) {
        return;
    }
    if HIDDEN_QEMU_HWND.swap(hwnd as isize, Ordering::SeqCst) == hwnd as isize {
        return;
    }
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new_ex = (ex & !(WS_EX_APPWINDOW as isize)) | (WS_EX_TOOLWINDOW as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex);
        let empty = CreateRectRgn(0, 0, 0, 0);
        SetWindowRgn(hwnd, empty, 1);
    }
}

/// Restores style/frame first, then clears region last so QEMU's first frame paints cleanly.
#[cfg(windows)]
pub fn lift_curtain(saved_rect: Option<(i32, i32, i32, i32)>) {
    use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, SetWindowRgn};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyWindow, GWL_EXSTYLE, GetWindowLongPtrW, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SWP_FRAMECHANGED, SetForegroundWindow, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    if !CURTAIN_ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    let mut q = HIDDEN_QEMU_HWND.swap(0, Ordering::SeqCst) as HWND;
    if q.is_null() {
        q = crate::close_guard::get_qemu_hwnd();
    }
    if !q.is_null() {
        unsafe {
            let ex = GetWindowLongPtrW(q, GWL_EXSTYLE);
            let new_ex = (ex & !(WS_EX_TOOLWINDOW as isize)) | (WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(q, GWL_EXSTYLE, new_ex);
            if let Some((x, y, w, h)) = saved_rect {
                SetWindowPos(q, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_FRAMECHANGED);
            } else {
                SetWindowPos(
                    q,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            crate::titlebar::apply_window_branding(q, "Try NT");
            SetWindowRgn(q, std::ptr::null_mut(), 1);
            InvalidateRect(q, std::ptr::null(), 1);
            ShowWindow(q, SW_SHOW);
            SetForegroundWindow(q);
        }
    }
    let s = SPLASH_HWND.swap(0, Ordering::SeqCst) as HWND;
    if !s.is_null() {
        unsafe { DestroyWindow(s) };
    }
}
