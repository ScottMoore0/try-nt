#[cfg(windows)]
use std::cell::RefCell;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{COLOR_BTNFACE, DeleteObject, HFONT};

#[cfg(windows)]
use crate::config::AppConfig;
#[cfg(windows)]
use crate::titlebar::{apply_window_branding, create_ui_font, from_wide_buf, to_wide};
#[cfg(windows)]
use trynt_vm::{BootFirmware, DisplayAdapter, StorageBus, TargetArch, VmConfig};

#[cfg(windows)]
pub fn show_info(hwnd: HWND, title: &str, body: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    let t = to_wide(title);
    let b = to_wide(body);
    unsafe { MessageBoxW(hwnd, b.as_ptr(), t.as_ptr(), MB_OK | MB_ICONINFORMATION) };
}

#[cfg(windows)]
pub fn show_error(hwnd: HWND, title: &str, body: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let t = to_wide(title);
    let b = to_wide(body);
    unsafe { MessageBoxW(hwnd, b.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR) };
}

#[cfg(windows)]
pub fn ask_yes_no(hwnd: HWND, title: &str, body: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW,
    };
    let t = to_wide(title);
    let b = to_wide(body);
    unsafe {
        MessageBoxW(
            hwnd,
            b.as_ptr(),
            t.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

#[cfg(windows)]
pub fn show_about(hwnd: HWND) {
    show_info(
        hwnd,
        "About Try NT",
        "Try NT v0.1.0\n\n\
         Independent, open-source Windows 11 desktop launcher for evaluating unmodified official LiberNT builds using QEMU + WHPX.\n\n\
         • Zero telemetry & offline-first privacy\n\
         • Built in 100% native Rust + Win32 (Common Controls v6)\n\
         • Not affiliated with or endorsed by the LiberNT Project or Microsoft Corporation.\n\
         • LiberNT is GPL-3.0 (https://github.com/LiberNT/LiberNT); QEMU is GPL-2.0; OVMF/EDK2 is BSD-2-Clause; Try NT is MIT.",
    );
}

#[cfg(windows)]
pub fn open_folder_in_explorer(dir: &Path) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let _ = std::fs::create_dir_all(dir);
    let verb = to_wide("open");
    let path = to_wide(&dir.to_string_lossy());
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(windows)]
pub fn copy_text_to_clipboard(text: &str) {
    let mut clip = crate::host_clip::HostClipboard::new();
    let h = trynt_proto::sha256_hex(text.as_bytes());
    clip.apply_inbound_text(text, h);
}

#[cfg(windows)]
fn set_font(hwnd: HWND, font: HFONT) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SETFONT};
    unsafe { SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1) };
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn create_ctrl(
    parent: HWND,
    cls: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
    font: HFONT,
) -> HWND {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_CHILD, WS_VISIBLE};
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let c = to_wide(cls);
    let t = to_wide(text);
    let ctrl = unsafe {
        CreateWindowExW(
            ex_style,
            c.as_ptr(),
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as _,
            hinst,
            std::ptr::null(),
        )
    };
    if !ctrl.is_null() && !font.is_null() {
        set_font(ctrl, font);
    }
    ctrl
}

#[cfg(windows)]
fn browse_folder_dialog(owner: HWND, title: &str) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{
        BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW,
        SHGetPathFromIDListW,
    };

    let t = to_wide(title);
    let mut bi: BROWSEINFOW = unsafe { std::mem::zeroed() };
    bi.hwndOwner = owner;
    bi.lpszTitle = t.as_ptr();
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    let pidl = unsafe { SHBrowseForFolderW(&bi) };
    if pidl.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let ok = unsafe { SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) };
    unsafe { CoTaskMemFree(pidl.cast()) };
    if ok != 0 {
        Some(PathBuf::from(from_wide_buf(&buf)))
    } else {
        None
    }
}

#[cfg(windows)]
fn pick_image_file_dialog(owner: HWND) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let mut file_buf = [0u16; 1024];
    let filter: Vec<u16> = "LiberNT Disk Images (*.img;*.qcow2)\0*.img;*.qcow2\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = to_wide("Select LiberNT Disk Image");
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
    if unsafe { GetOpenFileNameW(&mut ofn) } != 0 {
        Some(PathBuf::from(from_wide_buf(&file_buf)))
    } else {
        None
    }
}

#[cfg(windows)]
fn get_window_text(hwnd: HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buf = [0u16; 1024];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        String::new()
    }
}

// ============================================================================
// 1. Rich Native Win32 Setup & Download Wizard
// ============================================================================

#[cfg(windows)]
const ID_SETUP_ENABLE_WHPX: isize = 201;
#[cfg(windows)]
const ID_SETUP_DATA_EDIT: isize = 202;
#[cfg(windows)]
const ID_SETUP_DATA_BROWSE: isize = 203;
#[cfg(windows)]
const ID_SETUP_IMG_EDIT: isize = 204;
#[cfg(windows)]
const ID_SETUP_IMG_BROWSE: isize = 205;
#[cfg(windows)]
const ID_SETUP_PROGRESS: isize = 206;
#[cfg(windows)]
const ID_SETUP_STATUS: isize = 207;
#[cfg(windows)]
const ID_SETUP_PRIMARY: isize = 208;
#[cfg(windows)]
const ID_SETUP_CANCEL: isize = 209;
#[cfg(windows)]
const WM_APP_DL_PROGRESS: u32 = 0x8000 + 301;
#[cfg(windows)]
const WM_APP_DL_DONE: u32 = 0x8000 + 302;

#[cfg(windows)]
struct SetupState {
    cfg: AppConfig,
    whpx_ok: bool,
    h_data: HWND,
    h_img: HWND,
    h_prog: HWND,
    h_status: HWND,
    h_primary: HWND,
    h_cancel: HWND,
    downloading: bool,
    completed: bool,
    cancelled: bool,
    last_error: Option<String>,
}

#[cfg(windows)]
thread_local! {
    static SETUP_STATE: RefCell<Option<SetupState>> = const { RefCell::new(None) };
}

#[cfg(windows)]
pub fn show_setup_dialog(parent: HWND, cfg: &mut AppConfig, force_show: bool) -> Result<(), String> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Controls::{
        ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
        PBM_SETRANGE32,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DestroyWindow, DispatchMessageW,
        ES_AUTOHSCROLL, GetMessageW, GetSystemMetrics, MSG, RegisterClassW,
        SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW, ShowWindow, TranslateMessage, WNDCLASSW,
        WS_BORDER, WS_CAPTION, WS_EX_CLIENTEDGE, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    };

    let whpx = trynt_vm::check_whpx();
    let whpx_ok = whpx.is_available();
    let has_img = cfg.base_image.as_ref().map(|p| p.exists()).unwrap_or(false);
    if !force_show && whpx_ok && has_img {
        return Ok(());
    }

    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
    };
    unsafe { InitCommonControlsEx(&icc) };

    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let cls = to_wide("TryNT_SetupWizard");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(setup_wnd_proc),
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

    let w = 580;
    let h = 395;
    let x = (unsafe { GetSystemMetrics(SM_CXSCREEN) } - w) / 2;
    let y = (unsafe { GetSystemMetrics(SM_CYSCREEN) } - h) / 2;
    let title = to_wide("Try NT — Setup");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x.max(0),
            y.max(0),
            w,
            h,
            parent,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return Err("Failed to create Setup window".into());
    }
    apply_window_branding(hwnd, "Try NT — Setup");

    let f_title = create_ui_font("Segoe UI", 20, true);
    let f_body = create_ui_font("Segoe UI", 14, false);
    let f_bold = create_ui_font("Segoe UI", 14, true);

    create_ctrl(hwnd, "STATIC", "Set up Try NT", 0, 0, 20, 16, 400, 28, 0, f_title);
    create_ctrl(
        hwnd,
        "STATIC",
        "Unofficial community launcher for official LiberNT builds (UEFI + WHPX).",
        0,
        0,
        20,
        46,
        530,
        20,
        0,
        f_body,
    );

    let whpx_label = if whpx_ok {
        "WHPX: Ready (Hardware virtualization active)"
    } else {
        "WHPX: Not enabled — click Enable WHPX (Admin)"
    };
    create_ctrl(hwnd, "STATIC", whpx_label, 0, 0, 20, 82, 380, 22, 0, f_bold);
    let h_whpx_btn = create_ctrl(
        hwnd,
        "BUTTON",
        "Enable WHPX (Admin)",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        0,
        406,
        78,
        142,
        28,
        ID_SETUP_ENABLE_WHPX,
        f_body,
    );
    if whpx_ok {
        unsafe { EnableWindow(h_whpx_btn, 0) };
    }

    create_ctrl(hwnd, "STATIC", "VM Storage Folder (overlays, logs, Shared folder):", 0, 0, 20, 118, 400, 18, 0, f_body);
    let h_data = create_ctrl(
        hwnd,
        "EDIT",
        &cfg.data_dir.to_string_lossy(),
        ES_AUTOHSCROLL as u32 | WS_BORDER | WS_TABSTOP,
        WS_EX_CLIENTEDGE,
        20,
        140,
        430,
        26,
        ID_SETUP_DATA_EDIT,
        f_body,
    );
    create_ctrl(
        hwnd,
        "BUTTON",
        "Browse...",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        0,
        458,
        139,
        90,
        28,
        ID_SETUP_DATA_BROWSE,
        f_body,
    );

    create_ctrl(
        hwnd,
        "STATIC",
        "LiberNT Base Image (leave blank to download latest official release):",
        0,
        0,
        20,
        180,
        460,
        18,
        0,
        f_body,
    );
    let img_str = cfg
        .base_image
        .as_ref()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let h_img = create_ctrl(
        hwnd,
        "EDIT",
        &img_str,
        ES_AUTOHSCROLL as u32 | WS_BORDER | WS_TABSTOP,
        WS_EX_CLIENTEDGE,
        20,
        202,
        430,
        26,
        ID_SETUP_IMG_EDIT,
        f_body,
    );
    create_ctrl(
        hwnd,
        "BUTTON",
        "Select File...",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        0,
        458,
        201,
        90,
        28,
        ID_SETUP_IMG_BROWSE,
        f_body,
    );

    let h_prog = create_ctrl(
        hwnd,
        "msctls_progress32",
        "",
        0,
        0,
        20,
        248,
        528,
        22,
        ID_SETUP_PROGRESS,
        std::ptr::null_mut(),
    );
    unsafe { SendMessageW(h_prog, PBM_SETRANGE32, 0, 100) };

    let init_status = if has_img {
        "Ready to launch LiberNT."
    } else {
        "Click Download && Start to fetch the latest official LiberNT amd64 release (~231 MB)."
    };
    let h_status = create_ctrl(hwnd, "STATIC", init_status, 0, 0, 20, 276, 528, 22, ID_SETUP_STATUS, f_body);

    let primary_lbl = if has_img { "Start LiberNT" } else { "Download && Start" };
    let h_primary = create_ctrl(
        hwnd,
        "BUTTON",
        primary_lbl,
        BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
        0,
        308,
        312,
        142,
        32,
        ID_SETUP_PRIMARY,
        f_bold,
    );
    let h_cancel = create_ctrl(
        hwnd,
        "BUTTON",
        "Cancel",
        BS_PUSHBUTTON as u32 | WS_TABSTOP,
        0,
        458,
        312,
        90,
        32,
        ID_SETUP_CANCEL,
        f_body,
    );

    SETUP_STATE.with(|c| {
        *c.borrow_mut() = Some(SetupState {
            cfg: cfg.clone(),
            whpx_ok,
            h_data,
            h_img,
            h_prog,
            h_status,
            h_primary,
            h_cancel,
            downloading: false,
            completed: false,
            cancelled: false,
            last_error: None,
        });
    });

    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        windows_sys::Win32::Graphics::Gdi::UpdateWindow(hwnd);
    }

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let done = SETUP_STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| s.completed || s.cancelled)
                .unwrap_or(true)
        });
        if done {
            break;
        }
    }

    unsafe {
        DestroyWindow(hwnd);
        DeleteObject(f_title as _);
        DeleteObject(f_body as _);
        DeleteObject(f_bold as _);
    }

    let final_st = SETUP_STATE.with(|c| c.borrow_mut().take());
    if let Some(st) = final_st {
        if st.completed {
            *cfg = st.cfg;
            let _ = cfg.save();
            return Ok(());
        }
        if let Some(err) = st.last_error {
            return Err(err);
        }
    }
    Err("Setup cancelled.".into())
}

#[cfg(windows)]
unsafe extern "system" fn setup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows_sys::Win32::UI::Controls::PBM_SETPOS;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, PostMessageW, SendMessageW, SetWindowTextW, WM_CLOSE,
        WM_COMMAND,
    };

    match msg {
        WM_COMMAND => {
            let id = (wparam & 0xffff) as isize;
            match id {
                ID_SETUP_ENABLE_WHPX => {
                    if let Err(e) = trynt_vm::launch_enable_whpx_uac() {
                        show_error(hwnd, "Try NT — WHPX", &e.to_string());
                    } else {
                        show_info(
                            hwnd,
                            "Try NT — WHPX",
                            "Windows Hypervisor Platform enablement launched. Please restart Windows when DISM completes, then re-open Try NT.",
                        );
                    }
                }
                ID_SETUP_DATA_BROWSE => {
                    if let Some(dir) = browse_folder_dialog(hwnd, "Select VM Storage Folder") {
                        SETUP_STATE.with(|c| {
                            if let Some(ref st) = *c.borrow() {
                                let w = to_wide(&dir.to_string_lossy());
                                unsafe { SetWindowTextW(st.h_data, w.as_ptr()) };
                            }
                        });
                    }
                }
                ID_SETUP_IMG_BROWSE => {
                    if let Some(file) = pick_image_file_dialog(hwnd) {
                        SETUP_STATE.with(|c| {
                            if let Some(ref st) = *c.borrow() {
                                let w = to_wide(&file.to_string_lossy());
                                unsafe { SetWindowTextW(st.h_img, w.as_ptr()) };
                                let btn = to_wide("Start LiberNT");
                                unsafe { SetWindowTextW(st.h_primary, btn.as_ptr()) };
                            }
                        });
                    }
                }
                ID_SETUP_PRIMARY => {
                    let action = SETUP_STATE.with(|c| {
                        let mut b = c.borrow_mut();
                        let st = b.as_mut()?;
                        if st.downloading {
                            return None;
                        }
                        if !st.whpx_ok {
                            show_error(
                                hwnd,
                                "Try NT — WHPX Required",
                                "Enable Windows Hypervisor Platform (WHPX) first before launching LiberNT.",
                            );
                            return None;
                        }
                        let data_txt = get_window_text(st.h_data);
                        if !data_txt.trim().is_empty() {
                            st.cfg.data_dir = PathBuf::from(data_txt.trim());
                        }
                        let img_txt = get_window_text(st.h_img);
                        let img_path = PathBuf::from(img_txt.trim());
                        if !img_txt.trim().is_empty() && img_path.exists() {
                            st.cfg.base_image = Some(img_path);
                            st.completed = true;
                            return None;
                        }
                        st.downloading = true;
                        unsafe {
                            EnableWindow(st.h_primary, 0);
                            EnableWindow(st.h_cancel, 0);
                            SetWindowTextW(
                                st.h_status,
                                to_wide("Contacting GitHub Releases for latest official LiberNT amd64 build...").as_ptr(),
                            );
                        }
                        Some(st.cfg.data_dir.join("base"))
                    });

                    if let Some(base_dir) = action {
                        let hwnd_raw = hwnd as isize;
                        std::thread::spawn(move || {
                            let res = (|| -> Result<(PathBuf, String), String> {
                                let rel = trynt_vm::fetch_latest_official_release(TargetArch::Amd64)
                                    .map_err(|e| e.to_string())?;
                                let tag = rel.tag.clone();
                                let img = trynt_vm::download_and_prepare_image(
                                    &rel,
                                    &base_dir,
                                    |done, total| {
                                        let pct = done
                                            .saturating_mul(100)
                                            .checked_div(total)
                                            .unwrap_or(0)
                                            .min(100) as usize;
                                        let mb_done = (done / (1024 * 1024)) as isize;
                                        unsafe {
                                            PostMessageW(hwnd_raw as HWND, WM_APP_DL_PROGRESS, pct, mb_done);
                                        }
                                    },
                                )
                                .map_err(|e| e.to_string())?;
                                Ok((img, tag))
                            })();
                            let boxed = Box::new(res);
                            unsafe {
                                PostMessageW(
                                    hwnd_raw as HWND,
                                    WM_APP_DL_DONE,
                                    0,
                                    Box::into_raw(boxed) as isize,
                                );
                            }
                        });
                    }
                }
                ID_SETUP_CANCEL => {
                    SETUP_STATE.with(|c| {
                        if let Some(ref mut st) = *c.borrow_mut()
                            && !st.downloading
                        {
                            st.cancelled = true;
                        }
                    });
                }
                _ => {}
            }
            0
        }
        WM_APP_DL_PROGRESS => {
            let pct = wparam.min(100);
            let mb = lparam;
            SETUP_STATE.with(|c| {
                if let Some(ref st) = *c.borrow() {
                    unsafe {
                        SendMessageW(st.h_prog, PBM_SETPOS, pct, 0);
                        let msg = if pct >= 100 {
                            "Download complete — extracting LiberNT disk image...".to_string()
                        } else {
                            format!("Downloading official LiberNT amd64 image... {mb} MB ({pct}%)")
                        };
                        SetWindowTextW(st.h_status, to_wide(&msg).as_ptr());
                    }
                }
            });
            0
        }
        WM_APP_DL_DONE => {
            let res = unsafe { *Box::from_raw(lparam as *mut Result<(PathBuf, String), String>) };
            SETUP_STATE.with(|c| {
                if let Some(ref mut st) = *c.borrow_mut() {
                    st.downloading = false;
                    match res {
                        Ok((img, tag)) => {
                            st.cfg.base_image = Some(img);
                            st.cfg.image_tag = Some(tag);
                            st.completed = true;
                        }
                        Err(e) => {
                            st.last_error = Some(e.clone());
                            unsafe {
                                EnableWindow(st.h_primary, 1);
                                EnableWindow(st.h_cancel, 1);
                                SetWindowTextW(
                                    st.h_status,
                                    to_wide(&format!("Download failed: {e}")).as_ptr(),
                                );
                            }
                            show_error(hwnd, "Try NT — Download Failed", &e);
                        }
                    }
                }
            });
            0
        }
        WM_CLOSE => {
            SETUP_STATE.with(|c| {
                if let Some(ref mut st) = *c.borrow_mut()
                    && !st.downloading
                {
                    st.cancelled = true;
                }
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ============================================================================
// 2. Rich Native Win32 Settings Dialog
// ============================================================================

#[cfg(windows)]
const ID_SET_RAM: isize = 301;
#[cfg(windows)]
const ID_SET_CPU: isize = 302;
#[cfg(windows)]
const ID_SET_FW: isize = 303;
#[cfg(windows)]
const ID_SET_DISP: isize = 304;
#[cfg(windows)]
const ID_SET_STOR: isize = 305;
#[cfg(windows)]
const ID_SET_SHARE_CHK: isize = 306;
#[cfg(windows)]
const ID_SET_TOOLS_CHK: isize = 310;
#[cfg(windows)]
const ID_SET_SHARE_OPEN: isize = 307;
#[cfg(windows)]
const ID_SET_SAVE: isize = 308;
#[cfg(windows)]
const ID_SET_CANCEL: isize = 309;

#[cfg(windows)]
const RAM_OPTS: &[u32] = &[1024, 1536, 2048, 2560, 3072];
#[cfg(windows)]
const CPU_OPTS: &[u32] = &[2, 3, 4, 6, 8];

#[cfg(windows)]
struct SettingsState {
    cfg: AppConfig,
    h_ram: HWND,
    h_cpu: HWND,
    h_fw: HWND,
    h_disp: HWND,
    h_stor: HWND,
    h_share: HWND,
    h_tools: HWND,
    saved: bool,
    closed: bool,
}

#[cfg(windows)]
thread_local! {
    static SETTINGS_STATE: RefCell<Option<SettingsState>> = const { RefCell::new(None) };
}

#[cfg(windows)]
fn populate_combo(hwnd: HWND, items: &[&str], selected: usize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{CB_ADDSTRING, CB_SETCURSEL, SendMessageW};
    for it in items {
        let w = to_wide(it);
        unsafe { SendMessageW(hwnd, CB_ADDSTRING, 0, w.as_ptr() as isize) };
    }
    unsafe { SendMessageW(hwnd, CB_SETCURSEL, selected, 0) };
}

#[cfg(windows)]
pub fn show_settings_dialog(parent: HWND, cfg: &mut AppConfig) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CBS_DROPDOWNLIST,
        CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, MSG,
        RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW, ShowWindow,
        TranslateMessage, WNDCLASSW, WS_CAPTION, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    };

    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let cls = to_wide("TryNT_SettingsDlg");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(settings_wnd_proc),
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

    let w = 520;
    let h = 435;
    let x = (unsafe { GetSystemMetrics(SM_CXSCREEN) } - w) / 2;
    let y = (unsafe { GetSystemMetrics(SM_CYSCREEN) } - h) / 2;
    let title = to_wide("Try NT — Settings");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x.max(0),
            y.max(0),
            w,
            h,
            parent,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return false;
    }
    apply_window_branding(hwnd, "Try NT — Settings");

    let f_title = create_ui_font("Segoe UI", 18, true);
    let f_body = create_ui_font("Segoe UI", 14, false);
    let f_bold = create_ui_font("Segoe UI", 14, true);

    create_ctrl(hwnd, "STATIC", "Virtual Machine Settings", 0, 0, 20, 14, 340, 24, 0, f_title);
    create_ctrl(
        hwnd,
        "STATIC",
        "Hardware changes take effect the next time LiberNT starts.",
        0,
        0,
        20,
        40,
        460,
        18,
        0,
        f_body,
    );

    let cb_style = (CBS_DROPDOWNLIST as u32) | WS_VSCROLL | WS_TABSTOP;

    create_ctrl(hwnd, "STATIC", "Guest Memory (RAM):", 0, 0, 20, 74, 160, 22, 0, f_body);
    let h_ram = create_ctrl(hwnd, "COMBOBOX", "", cb_style, 0, 185, 70, 300, 180, ID_SET_RAM, f_body);
    let ram_idx = RAM_OPTS.iter().position(|&r| r == cfg.ram_mib).unwrap_or(2);
    populate_combo(
        h_ram,
        &[
            "1024 MiB",
            "1536 MiB",
            "2048 MiB (Recommended)",
            "2560 MiB",
            "3072 MiB (Safe DMA Maximum)",
        ],
        ram_idx,
    );

    create_ctrl(hwnd, "STATIC", "Virtual CPUs:", 0, 0, 20, 112, 160, 22, 0, f_body);
    let h_cpu = create_ctrl(hwnd, "COMBOBOX", "", cb_style, 0, 185, 108, 300, 160, ID_SET_CPU, f_body);
    let cpu_idx = CPU_OPTS.iter().position(|&c| c == cfg.cpus).unwrap_or(2);
    populate_combo(h_cpu, &["2 vCPUs", "3 vCPUs", "4 vCPUs (Recommended)", "6 vCPUs", "8 vCPUs"], cpu_idx);

    create_ctrl(hwnd, "STATIC", "Boot Firmware:", 0, 0, 20, 150, 160, 22, 0, f_body);
    let h_fw = create_ctrl(hwnd, "COMBOBOX", "", cb_style, 0, 185, 146, 300, 120, ID_SET_FW, f_body);
    populate_combo(
        h_fw,
        &["UEFI — OVMF (Recommended)", "Legacy BIOS (FreeLoader)"],
        if cfg.firmware == BootFirmware::Uefi { 0 } else { 1 },
    );

    create_ctrl(hwnd, "STATIC", "Display Adapter:", 0, 0, 20, 188, 160, 22, 0, f_body);
    let h_disp = create_ctrl(hwnd, "COMBOBOX", "", cb_style, 0, 185, 184, 300, 120, ID_SET_DISP, f_body);
    populate_combo(
        h_disp,
        &["Bochs Display + EDID (WDDM qemuvga)", "Standard VGA (-vga std)"],
        if cfg.display == DisplayAdapter::BochsDisplayEdid { 0 } else { 1 },
    );

    create_ctrl(hwnd, "STATIC", "Storage Bus:", 0, 0, 20, 226, 160, 22, 0, f_body);
    let h_stor = create_ctrl(hwnd, "COMBOBOX", "", cb_style, 0, 185, 222, 300, 120, ID_SET_STOR, f_body);
    populate_combo(
        h_stor,
        &["NVMe — StorPort (stornvme.sys)", "AHCI SATA (storahci.sys)"],
        if cfg.storage == StorageBus::Nvme { 0 } else { 1 },
    );

    let h_share = create_ctrl(
        hwnd,
        "BUTTON",
        "Enable Shared Folder sync (Shared <-> HostShared)",
        (BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
        0,
        20,
        266,
        460,
        22,
        ID_SET_SHARE_CHK,
        f_body,
    );
    unsafe { SendMessageW(h_share, BM_SETCHECK, if cfg.share_enabled { 1 } else { 0 }, 0) };

    let h_tools = create_ctrl(
        hwnd,
        "BUTTON",
        "Mount Guest Tools USB drive (optional clipboard && Shared Folder agent)",
        (BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
        0,
        20,
        294,
        470,
        22,
        ID_SET_TOOLS_CHK,
        f_body,
    );
    unsafe { SendMessageW(h_tools, BM_SETCHECK, if cfg.attach_guest_tools { 1 } else { 0 }, 0) };

    create_ctrl(
        hwnd,
        "BUTTON",
        "Open Shared Folder",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        0,
        20,
        332,
        150,
        28,
        ID_SET_SHARE_OPEN,
        f_body,
    );

    create_ctrl(
        hwnd,
        "BUTTON",
        "Save Settings",
        (BS_DEFPUSHBUTTON as u32) | WS_TABSTOP,
        0,
        268,
        352,
        120,
        32,
        ID_SET_SAVE,
        f_bold,
    );
    create_ctrl(
        hwnd,
        "BUTTON",
        "Cancel",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        0,
        396,
        352,
        90,
        32,
        ID_SET_CANCEL,
        f_body,
    );

    SETTINGS_STATE.with(|c| {
        *c.borrow_mut() = Some(SettingsState {
            cfg: cfg.clone(),
            h_ram,
            h_cpu,
            h_fw,
            h_disp,
            h_stor,
            h_share,
            h_tools,
            saved: false,
            closed: false,
        });
    });

    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        windows_sys::Win32::Graphics::Gdi::UpdateWindow(hwnd);
    }

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let closed = SETTINGS_STATE.with(|c| c.borrow().as_ref().map(|s| s.closed).unwrap_or(true));
        if closed {
            break;
        }
    }

    unsafe {
        DestroyWindow(hwnd);
        DeleteObject(f_title as _);
        DeleteObject(f_body as _);
        DeleteObject(f_bold as _);
    }

    if let Some(st) = SETTINGS_STATE.with(|c| c.borrow_mut().take())
        && st.saved
    {
        *cfg = st.cfg;
        let _ = cfg.save();
        return true;
    }
    false
}

#[cfg(windows)]
unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BM_GETCHECK, CB_GETCURSEL, DefWindowProcW, SendMessageW, WM_CLOSE, WM_COMMAND,
    };
    match msg {
        WM_COMMAND => {
            let id = (wparam & 0xffff) as isize;
            match id {
                ID_SET_SHARE_OPEN => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(ref st) = *c.borrow() {
                            open_folder_in_explorer(&st.cfg.data_dir.join("Shared"));
                        }
                    });
                }
                ID_SET_SAVE => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(ref mut st) = *c.borrow_mut() {
                            let ram_i = unsafe { SendMessageW(st.h_ram, CB_GETCURSEL, 0, 0) } as usize;
                            let cpu_i = unsafe { SendMessageW(st.h_cpu, CB_GETCURSEL, 0, 0) } as usize;
                            let fw_i = unsafe { SendMessageW(st.h_fw, CB_GETCURSEL, 0, 0) } as usize;
                            let disp_i = unsafe { SendMessageW(st.h_disp, CB_GETCURSEL, 0, 0) } as usize;
                            let stor_i = unsafe { SendMessageW(st.h_stor, CB_GETCURSEL, 0, 0) } as usize;
                            let share_chk = unsafe { SendMessageW(st.h_share, BM_GETCHECK, 0, 0) };
                            let tools_chk = unsafe { SendMessageW(st.h_tools, BM_GETCHECK, 0, 0) };
                            if let Some(&r) = RAM_OPTS.get(ram_i) {
                                st.cfg.ram_mib = r;
                            }
                            if let Some(&cpus) = CPU_OPTS.get(cpu_i) {
                                st.cfg.cpus = cpus;
                            }
                            st.cfg.firmware = if fw_i == 0 { BootFirmware::Uefi } else { BootFirmware::Bios };
                            st.cfg.display = if disp_i == 0 {
                                DisplayAdapter::BochsDisplayEdid
                            } else {
                                DisplayAdapter::StdVga
                            };
                            st.cfg.storage = if stor_i == 0 { StorageBus::Nvme } else { StorageBus::Ahci };
                            st.cfg.share_enabled = share_chk != 0;
                            st.cfg.attach_guest_tools = tools_chk != 0;
                            st.saved = true;
                            st.closed = true;
                        }
                    });
                }
                ID_SET_CANCEL => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(ref mut st) = *c.borrow_mut() {
                            st.closed = true;
                        }
                    });
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            SETTINGS_STATE.with(|c| {
                if let Some(ref mut st) = *c.borrow_mut() {
                    st.closed = true;
                }
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ============================================================================
// 3. Enhanced Native Win32 COM1 Serial Log Viewer
// ============================================================================

#[cfg(windows)]
const ID_LOG_EDIT: isize = 401;
#[cfg(windows)]
const ID_LOG_REFRESH: isize = 402;
#[cfg(windows)]
const ID_LOG_COPY_REPORT: isize = 403;
#[cfg(windows)]
const ID_LOG_CLOSE: isize = 404;

#[cfg(windows)]
struct LogViewerState {
    log_path: PathBuf,
    vm_cfg: VmConfig,
    h_edit: HWND,
}

#[cfg(windows)]
thread_local! {
    static LOG_STATE: RefCell<Option<LogViewerState>> = const { RefCell::new(None) };
}

#[cfg(windows)]
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

#[cfg(windows)]
fn load_log_tail(path: &Path) -> String {
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|_| "(No COM1 serial output captured yet.)".into());
    let clean = strip_ansi(&content);
    let lines: Vec<&str> = clean.lines().collect();
    lines[lines.len().saturating_sub(400)..].join("\r\n")
}

#[cfg(windows)]
pub fn show_com1_log_window(parent: HWND, log_path: &Path, vm_cfg: &VmConfig) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BS_PUSHBUTTON, CreateWindowExW, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY,
        RegisterClassW, SW_SHOW, ShowWindow, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_EX_CLIENTEDGE,
        WS_HSCROLL, WS_OVERLAPPEDWINDOW, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    };

    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let cls = to_wide("TryNT_LogViewer");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(log_wnd_proc),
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

    let title = to_wide("Try NT — COM1 Serial Log");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CAPTION | WS_SYSMENU,
            160,
            120,
            820,
            560,
            parent,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return;
    }
    apply_window_branding(hwnd, "Try NT — COM1 Serial Log");

    let f_mono = create_ui_font("Consolas", 13, false);
    let f_ui = create_ui_font("Segoe UI", 14, false);
    let tail = load_log_tail(log_path);
    let h_edit = create_ctrl(
        hwnd,
        "EDIT",
        &tail,
        WS_VSCROLL
            | WS_HSCROLL
            | WS_BORDER
            | (ES_MULTILINE as u32)
            | (ES_READONLY as u32)
            | (ES_AUTOVSCROLL as u32)
            | (ES_AUTOHSCROLL as u32),
        WS_EX_CLIENTEDGE,
        10,
        10,
        784,
        460,
        ID_LOG_EDIT,
        f_mono,
    );
    create_ctrl(
        hwnd,
        "BUTTON",
        "Refresh",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        0,
        10,
        480,
        96,
        30,
        ID_LOG_REFRESH,
        f_ui,
    );
    create_ctrl(
        hwnd,
        "BUTTON",
        "Copy Sanitized Bug Report",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        0,
        116,
        480,
        200,
        30,
        ID_LOG_COPY_REPORT,
        f_ui,
    );
    create_ctrl(
        hwnd,
        "BUTTON",
        "Close",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        0,
        704,
        480,
        90,
        30,
        ID_LOG_CLOSE,
        f_ui,
    );

    LOG_STATE.with(|c| {
        *c.borrow_mut() = Some(LogViewerState {
            log_path: log_path.to_path_buf(),
            vm_cfg: vm_cfg.clone(),
            h_edit,
        });
    });
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        windows_sys::Win32::Graphics::Gdi::UpdateWindow(hwnd);
    }
}

#[cfg(windows)]
unsafe extern "system" fn log_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, DestroyWindow, SetWindowTextW, WM_COMMAND,
    };
    if msg == WM_COMMAND {
        match (wparam & 0xffff) as isize {
            ID_LOG_REFRESH => {
                LOG_STATE.with(|c| {
                    if let Some(ref st) = *c.borrow() {
                        let tail = load_log_tail(&st.log_path);
                        unsafe { SetWindowTextW(st.h_edit, to_wide(&tail).as_ptr()) };
                    }
                });
                return 0;
            }
            ID_LOG_COPY_REPORT => {
                LOG_STATE.with(|c| {
                    if let Some(ref st) = *c.borrow()
                        && let Ok(report) = trynt_vm::export_sanitized_bug_report(&st.vm_cfg, 250)
                    {
                        copy_text_to_clipboard(&report);
                        show_info(
                            hwnd,
                            "Try NT",
                            "Sanitized bug report copied to clipboard (usernames and local paths redacted).",
                        );
                    }
                });
                return 0;
            }
            ID_LOG_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                return 0;
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
