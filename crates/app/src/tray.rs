#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, POINT};

#[cfg(windows)]
pub const WM_APP_TRAY: u32 = 0x8000 + 200;

#[cfg(windows)]
pub const IDM_SHOW_VM: usize = 1001;
#[cfg(windows)]
pub const IDM_OPEN_SHARED: usize = 1002;
#[cfg(windows)]
pub const IDM_LOGS: usize = 1003;
#[cfg(windows)]
pub const IDM_COPY_BUG_REPORT: usize = 1004;
#[cfg(windows)]
pub const IDM_SETTINGS: usize = 1005;
#[cfg(windows)]
pub const IDM_RESET_VM: usize = 1006;
#[cfg(windows)]
pub const IDM_ABOUT: usize = 1007;
#[cfg(windows)]
pub const IDM_QUIT: usize = 1008;

#[cfg(windows)]
pub struct TrayIcon {
    hwnd: HWND,
    uid: u32,
}

#[cfg(windows)]
impl TrayIcon {
    pub fn create(hwnd: HWND) -> Self {
        use windows_sys::Win32::UI::Shell::{
            NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NOTIFYICONDATAW, Shell_NotifyIconW,
        };

        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = crate::titlebar::load_app_icon(16);
        let tip = crate::titlebar::to_wide("Try NT");
        for (dst, src) in nid.szTip.iter_mut().zip(tip.iter()) {
            *dst = *src;
        }
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
        Self { hwnd, uid: 1 }
    }

    pub fn show_menu(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, MF_SEPARATOR, MF_STRING,
            SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TrackPopupMenu,
        };
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let add = |id: usize, label: &str| {
                let w = crate::titlebar::to_wide(label);
                AppendMenuW(menu, MF_STRING, id, w.as_ptr());
            };
            add(IDM_SHOW_VM, "Show LiberNT Window");
            add(IDM_OPEN_SHARED, "Open Shared Folder");
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            add(IDM_LOGS, "View COM1 Serial Logs...");
            add(IDM_COPY_BUG_REPORT, "Copy Sanitized Bug Report");
            add(IDM_SETTINGS, "Settings...");
            add(IDM_RESET_VM, "Factory Reset LiberNT...");
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            add(IDM_ABOUT, "About Try NT");
            add(IDM_QUIT, "Shut Down & Quit");

            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.hwnd);
            TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                std::ptr::null(),
            );
            DestroyMenu(menu);
        }
    }
}

#[cfg(windows)]
impl Drop for TrayIcon {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::Shell::{NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = self.uid;
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }
}
