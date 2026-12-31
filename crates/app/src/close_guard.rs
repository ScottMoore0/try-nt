#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};

#[cfg(windows)]
static TARGET_PID: AtomicU32 = AtomicU32::new(0);
#[cfg(windows)]
static QEMU_HWND: AtomicIsize = AtomicIsize::new(0);
#[cfg(windows)]
static CLOSE_REQUESTED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static CONFIRM_OPEN: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static MAIN_MSG_HWND: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
pub const WM_APP_CONFIRM_CLOSE: u32 = 0x8000 + 101;

#[cfg(windows)]
pub fn set_target_vm(pid: u32, main_hwnd: HWND) {
    TARGET_PID.store(pid, Ordering::SeqCst);
    MAIN_MSG_HWND.store(main_hwnd as isize, Ordering::SeqCst);
}

#[cfg(windows)]
pub fn set_qemu_hwnd(hwnd: HWND) {
    QEMU_HWND.store(hwnd as isize, Ordering::SeqCst);
}

#[cfg(windows)]
pub fn get_qemu_hwnd() -> HWND {
    QEMU_HWND.load(Ordering::SeqCst) as HWND
}

#[cfg(windows)]
pub fn is_qemu_display_window(hwnd: HWND, qemu_pid: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetWindowThreadProcessId, IsWindowVisible,
    };
    if hwnd.is_null() || qemu_pid == 0 {
        return false;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if root.is_null() || unsafe { IsWindowVisible(root) } == 0 {
        return false;
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(root, &mut pid) };
    pid == qemu_pid
}

#[cfg(windows)]
pub struct CloseHooks {
    mouse_hook: *mut core::ffi::c_void,
    kbd_hook: *mut core::ffi::c_void,
}

#[cfg(windows)]
impl CloseHooks {
    pub fn install() -> Self {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowsHookExW, WH_KEYBOARD_LL, WH_MOUSE_LL,
        };
        let hmod = unsafe { GetModuleHandleW(std::ptr::null()) };
        let mouse_hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), hmod, 0) };
        let kbd_hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_hook_proc), hmod, 0) };
        Self { mouse_hook, kbd_hook }
    }
}

#[cfg(windows)]
impl Drop for CloseHooks {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::UnhookWindowsHookEx;
        unsafe {
            if !self.mouse_hook.is_null() {
                UnhookWindowsHookEx(self.mouse_hook);
            }
            if !self.kbd_hook.is_null() {
                UnhookWindowsHookEx(self.kbd_hook);
            }
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HTCLOSE, MSLLHOOKSTRUCT, PostMessageW, SendMessageW, WM_LBUTTONDOWN,
        WM_NCHITTEST, WindowFromPoint,
    };
    if code >= 0 && wparam as u32 == WM_LBUTTONDOWN {
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        let pt: POINT = info.pt;
        let hwnd = unsafe { WindowFromPoint(pt) };
        let pid = TARGET_PID.load(Ordering::SeqCst);
        if is_qemu_display_window(hwnd, pid) {
            let lp = ((pt.x as u32 & 0xffff) | ((pt.y as u32 & 0xffff) << 16)) as LPARAM;
            let hit = unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, lp) };
            if hit == HTCLOSE as isize {
                QEMU_HWND.store(hwnd as isize, Ordering::SeqCst);
                if !CLOSE_REQUESTED.swap(true, Ordering::SeqCst) {
                    let main_h = MAIN_MSG_HWND.load(Ordering::SeqCst) as HWND;
                    if !main_h.is_null() {
                        unsafe { PostMessageW(main_h, WM_APP_CONFIRM_CLOSE, 0, 0) };
                    }
                }
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

#[cfg(windows)]
unsafe extern "system" fn kbd_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetForegroundWindow, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, PostMessageW,
        WM_SYSKEYDOWN,
    };
    const VK_F4: u32 = 0x73;
    if code >= 0 && wparam as u32 == WM_SYSKEYDOWN {
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if info.vkCode == VK_F4 && (info.flags & LLKHF_ALTDOWN) != 0 {
            let fg = unsafe { GetForegroundWindow() };
            let pid = TARGET_PID.load(Ordering::SeqCst);
            if is_qemu_display_window(fg, pid) {
                QEMU_HWND.store(fg as isize, Ordering::SeqCst);
                if !CLOSE_REQUESTED.swap(true, Ordering::SeqCst) {
                    let main_h = MAIN_MSG_HWND.load(Ordering::SeqCst) as HWND;
                    if !main_h.is_null() {
                        unsafe { PostMessageW(main_h, WM_APP_CONFIRM_CLOSE, 0, 0) };
                    }
                }
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

#[cfg(windows)]
pub fn confirm_graceful_shutdown() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    if CONFIRM_OPEN.swap(true, Ordering::SeqCst) {
        return false;
    }
    let text = crate::titlebar::to_wide(
        "Shut down LiberNT gracefully?\n\nUnsaved work inside the virtual machine will be closed cleanly.",
    );
    let cap = crate::titlebar::to_wide("Try NT");
    let rc = unsafe {
        MessageBoxW(
            get_qemu_hwnd(),
            text.as_ptr(),
            cap.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    CONFIRM_OPEN.store(false, Ordering::SeqCst);
    CLOSE_REQUESTED.store(false, Ordering::SeqCst);
    rc == IDYES
}

#[cfg(windows)]
pub fn register_shutdown_block_reason(hwnd: HWND) {
    use windows_sys::Win32::System::Shutdown::ShutdownBlockReasonCreate;
    let reason = crate::titlebar::to_wide("Shutting down LiberNT cleanly...");
    unsafe { ShutdownBlockReasonCreate(hwnd, reason.as_ptr()) };
}

#[cfg(windows)]
pub fn clear_shutdown_block_reason(hwnd: HWND) {
    use windows_sys::Win32::System::Shutdown::ShutdownBlockReasonDestroy;
    unsafe { ShutdownBlockReasonDestroy(hwnd) };
}
