#[cfg(windows)]
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;

#[cfg(windows)]
pub const WM_APP_QEMU_RESIZED: u32 = 0x8000 + 102;
#[cfg(windows)]
pub const WM_APP_QEMU_DESTROYED: u32 = 0x8000 + 103;

#[cfg(windows)]
static HOOK_QEMU_PID: AtomicU32 = AtomicU32::new(0);
#[cfg(windows)]
static HOOK_MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
pub fn adopt_existing_qemu_window(qemu_pid: u32) -> Option<HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };
    struct Ctx {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: isize) -> i32 {
        let ctx = unsafe { &mut *(lparam as *mut Ctx) };
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == ctx.pid && unsafe { IsWindowVisible(hwnd) } != 0 {
            ctx.found = hwnd;
            return 0;
        }
        1
    }
    let mut ctx = Ctx {
        pid: qemu_pid,
        found: std::ptr::null_mut(),
    };
    unsafe { EnumWindows(Some(cb), (&mut ctx as *mut Ctx) as isize) };
    if !ctx.found.is_null() {
        crate::close_guard::set_qemu_hwnd(ctx.found);
        crate::titlebar::apply_window_branding(ctx.found, "Try NT");
        if crate::boot_curtain::is_active() {
            crate::boot_curtain::cloak_qemu_window(ctx.found);
        }
        Some(ctx.found)
    } else {
        None
    }
}

#[cfg(windows)]
pub struct WinEventEnforcer {
    h_obj: *mut core::ffi::c_void,
    h_move: *mut core::ffi::c_void,
}

#[cfg(windows)]
impl WinEventEnforcer {
    pub fn install(qemu_pid: u32, main_hwnd: HWND) -> Self {
        use windows_sys::Win32::UI::Accessibility::SetWinEventHook;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_CREATE, EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_MOVESIZEEND,
            EVENT_SYSTEM_MOVESIZESTART, WINEVENT_OUTOFCONTEXT,
        };
        HOOK_QEMU_PID.store(qemu_pid, Ordering::SeqCst);
        HOOK_MAIN_HWND.store(main_hwnd as isize, Ordering::SeqCst);
        let h_obj = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_CREATE,
                EVENT_OBJECT_NAMECHANGE,
                std::ptr::null_mut(),
                Some(win_event_proc),
                qemu_pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        let h_move = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZESTART,
                EVENT_SYSTEM_MOVESIZEEND,
                std::ptr::null_mut(),
                Some(win_event_proc),
                qemu_pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        Self { h_obj, h_move }
    }
}

#[cfg(windows)]
impl Drop for WinEventEnforcer {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::Accessibility::UnhookWinEvent;
        unsafe {
            if !self.h_obj.is_null() {
                UnhookWinEvent(self.h_obj);
            }
            if !self.h_move.is_null() {
                UnhookWinEvent(self.h_move);
            }
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn win_event_proc(
    _hook: *mut core::ffi::c_void,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW,
        EVENT_SYSTEM_MOVESIZEEND, OBJID_WINDOW, PostMessageW,
    };
    if id_object != OBJID_WINDOW || hwnd.is_null() {
        return;
    }
    let pid = HOOK_QEMU_PID.load(Ordering::SeqCst);
    let main_h = HOOK_MAIN_HWND.load(Ordering::SeqCst) as HWND;

    match event {
        EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW
            if crate::close_guard::is_qemu_display_window(hwnd, pid) =>
        {
            crate::close_guard::set_qemu_hwnd(hwnd);
            crate::titlebar::apply_window_branding(hwnd, "Try NT");
            if crate::boot_curtain::is_active() {
                crate::boot_curtain::cloak_qemu_window(hwnd);
            }
        }
        EVENT_OBJECT_NAMECHANGE
            if crate::close_guard::is_qemu_display_window(hwnd, pid) => {
                crate::close_guard::set_qemu_hwnd(hwnd);
                crate::titlebar::apply_window_branding(hwnd, "Try NT");
            }
        EVENT_SYSTEM_MOVESIZEEND => {
            if crate::close_guard::is_qemu_display_window(hwnd, pid) && !main_h.is_null()
                && let Some((w, h)) = crate::titlebar::get_client_size(hwnd) {
                    unsafe { PostMessageW(main_h, WM_APP_QEMU_RESIZED, w as usize, h as isize) };
                }
        }
        EVENT_OBJECT_DESTROY if hwnd == crate::close_guard::get_qemu_hwnd() => {
            // SDL2 may recreate HWNDs on mode switches; actual VM exit is detected via `VmHandle::is_running()`.
            crate::close_guard::set_qemu_hwnd(std::ptr::null_mut());
        }
        _ => {}
    }
}
