#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod boot_curtain;
mod close_guard;
mod config;
mod host_clip;
mod titlebar;
mod tray;
mod ui_dialogs;
mod win_hooks;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use trynt_proto::Message;
use trynt_vm::runner::discover_qemu_dir;
use trynt_vm::{
    BridgeEvent, HostBridge, VmConfig, VmHandle, create_or_reset_overlay,
    export_sanitized_bug_report,
};

struct CliArgs {
    data_dir: Option<PathBuf>,
    base_image: Option<PathBuf>,
    dev_tools_dir: Option<PathBuf>,
    headless_smoke: bool,
    force_setup: bool,
    settings_only: bool,
}

impl CliArgs {
    fn parse() -> Self {
        let mut out = Self {
            data_dir: None,
            base_image: None,
            dev_tools_dir: None,
            headless_smoke: false,
            force_setup: false,
            settings_only: false,
        };
        let mut it = std::env::args().skip(1);
        while let Some(a) = it.next() {
            match a.as_str() {
                "--data-dir" => out.data_dir = it.next().map(PathBuf::from),
                "--base-image" => out.base_image = it.next().map(PathBuf::from),
                "--dev-tools-dir" => out.dev_tools_dir = it.next().map(PathBuf::from),
                "--headless-smoke" => out.headless_smoke = true,
                "--setup" => out.force_setup = true,
                "--settings" => out.settings_only = true,
                _ => {}
            }
        }
        out
    }
}

fn main() {
    let cli = CliArgs::parse();
    let mut cfg = config::AppConfig::load();
    if let Some(d) = cli.data_dir {
        cfg.data_dir = d;
    }
    if let Some(b) = cli.base_image {
        cfg.base_image = Some(b);
    }

    let app_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let Some(qemu_dir) = discover_qemu_dir(&app_dir) else {
        #[cfg(windows)]
        ui_dialogs::show_error(
            std::ptr::null_mut(),
            "Try NT — QEMU Missing",
            "Bundled QEMU runtime not found next to TryNT.exe or in C:\\Program Files\\qemu.",
        );
        return;
    };

    if cli.headless_smoke {
        let mut vm_cfg = cfg.to_vm_config(qemu_dir, cli.dev_tools_dir);
        vm_cfg.headless = true;
        if let Err(e) = run_headless_smoke(vm_cfg) {
            eprintln!("HEADLESS_SMOKE_ERR: {e}");
            std::process::exit(1);
        }
        return;
    }

    #[cfg(windows)]
    if cli.settings_only {
        ui_dialogs::show_settings_dialog(std::ptr::null_mut(), &mut cfg);
        return;
    }

    #[cfg(windows)]
    run_windows_app(cfg, app_dir, qemu_dir, cli.dev_tools_dir, cli.force_setup);
}

#[cfg(windows)]
fn prepare_guest_tools_dir(app_dir: &std::path::Path, data_dir: &std::path::Path) -> Option<PathBuf> {
    let guest_src = app_dir.join("trynt-guest.exe");
    if !guest_src.exists() {
        return None;
    }
    let dir = data_dir.join("guest-tools");
    std::fs::create_dir_all(&dir).ok()?;
    let _ = std::fs::copy(&guest_src, dir.join("trynt-guest.exe"));
    let _ = std::fs::write(
        dir.join("START-GUEST-AGENT.bat"),
        "@echo off\r\necho Starting Try NT Guest Agent (Clipboard, Shared Folder, Clean Shutdown)...\r\n\"%~dp0trynt-guest.exe\" --console\r\n",
    );
    let _ = std::fs::write(
        dir.join("README.txt"),
        "Try NT Guest Tools\r\n==================\r\nRun START-GUEST-AGENT.bat to enable bidirectional clipboard sync, Shared Folder sync (C:\\Users\\Public\\HostShared), display resize, and graceful agent shutdown.\r\n",
    );
    Some(dir)
}

fn run_headless_smoke(vm_cfg: VmConfig) -> Result<(), Box<dyn std::error::Error>> {
    let bridge = HostBridge::start(vm_cfg.agent_port, vm_cfg.shared_dir(), true)?;
    let mut vm = VmHandle::spawn(&vm_cfg)?;
    bridge.set_qemu_pid(vm.pid());
    std::thread::sleep(Duration::from_secs(20));
    let status = vm.qmp_connect(Duration::from_secs(5))?.query_status()?;
    println!("HEADLESS_SMOKE_STATUS={status} PID={}", vm.pid());
    let _ = vm.qmp_powerdown();
    if vm.wait_exit_timeout(Duration::from_secs(15))?.is_none() {
        let _ = vm.kill();
    }
    bridge.stop();
    Ok(())
}

#[cfg(windows)]
fn run_windows_app(
    mut cfg: config::AppConfig,
    app_dir: PathBuf,
    qemu_dir: PathBuf,
    dev_tools_dir: Option<PathBuf>,
    force_setup: bool,
) {
    use std::cell::RefCell;
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Controls::{ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer, MSG,
        PostQuitMessage, RegisterClassW, SW_RESTORE, SetForegroundWindow, SetTimer, ShowWindow,
        TranslateMessage, WM_COMMAND, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONDBLCLK,
        WM_QUERYENDSESSION, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    };

    // Single-instance guard.
    let mtx_name = titlebar::to_wide(r"Local\TryNT_SingleInstance");
    let _mtx = unsafe { CreateMutexW(std::ptr::null(), 0, mtx_name.as_ptr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }

    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES,
    };
    unsafe { InitCommonControlsEx(&icc) };

    if let Err(err) = ui_dialogs::show_setup_dialog(std::ptr::null_mut(), &mut cfg, force_setup) {
        boot_curtain::lift_curtain(None);
        if err != "Setup cancelled." {
            ui_dialogs::show_error(std::ptr::null_mut(), "Try NT", &err);
        }
        return;
    }

    let tools_dir = dev_tools_dir.or_else(|| {
        if cfg.attach_guest_tools {
            prepare_guest_tools_dir(&app_dir, &cfg.data_dir)
        } else {
            None
        }
    });
    let vm_cfg = cfg.to_vm_config(qemu_dir, tools_dir);
    let bridge = match HostBridge::start(vm_cfg.agent_port, vm_cfg.shared_dir(), true) {
        Ok(b) => b,
        Err(e) => {
            boot_curtain::lift_curtain(None);
            ui_dialogs::show_error(std::ptr::null_mut(), "Try NT — Bridge Error", &e.to_string());
            return;
        }
    };

    if !boot_curtain::is_active() {
        boot_curtain::start_splash("Starting LiberNT (WHPX + UEFI)...");
    }

    let vm = match VmHandle::spawn(&vm_cfg) {
        Ok(v) => v,
        Err(e) => {
            boot_curtain::lift_curtain(None);
            ui_dialogs::show_error(std::ptr::null_mut(), "Try NT — Launch Failed", &e.to_string());
            return;
        }
    };
    let qemu_pid = vm.pid();
    bridge.set_qemu_pid(qemu_pid);

    // Hidden message-only host window for tray, timers, WM_QUERYENDSESSION, and hook callbacks.
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let cls = titlebar::to_wide("TryNT_HostMsgWnd");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(host_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: cls.as_ptr(),
    };
    unsafe { RegisterClassW(&wc) };

    let main_hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            titlebar::to_wide("Try NT Host").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };

    close_guard::set_target_vm(qemu_pid, main_hwnd);
    let _close_hooks = close_guard::CloseHooks::install();
    let _win_hooks = win_hooks::WinEventEnforcer::install(qemu_pid, main_hwnd);
    let tray_icon = tray::TrayIcon::create(main_hwnd);

    struct RuntimeState {
        cfg: config::AppConfig,
        vm_cfg: VmConfig,
        vm: VmHandle,
        bridge: HostBridge,
        clip: host_clip::HostClipboard,
        tray: tray::TrayIcon,
        started_at: Instant,
        shutting_down: bool,
    }

    thread_local! {
        static STATE: RefCell<Option<RuntimeState>> = const { RefCell::new(None) };
    }

    fn perform_graceful_shutdown(st: &mut RuntimeState) {
        if st.shutting_down {
            return;
        }
        st.shutting_down = true;
        if let Some(rect) = titlebar::get_window_rect(close_guard::get_qemu_hwnd()) {
            st.cfg.window_pos = Some(rect);
            let _ = st.cfg.save();
        }
        if st.bridge.is_connected() {
            let _ = st.bridge.send(&Message::Shutdown);
        } else {
            let _ = st.vm.qmp_powerdown();
        }
        if st.vm.wait_exit_timeout(Duration::from_secs(12)).ok().flatten().is_none() {
            let _ = st.vm.qmp_powerdown();
            if st.vm.wait_exit_timeout(Duration::from_secs(8)).ok().flatten().is_none() {
                let _ = st.vm.kill();
            }
        }
        st.bridge.stop();
    }

    unsafe extern "system" fn host_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TIMER => {
                STATE.with(|cell| {
                    if let Some(ref mut st) = *cell.borrow_mut() {
                        if close_guard::get_qemu_hwnd().is_null() {
                            win_hooks::adopt_existing_qemu_window(st.vm.pid());
                        }
                        // Lift boot curtain once guest connects or after 12s fallback on unmodified stock images.
                        if boot_curtain::is_active()
                            && (st.bridge.is_connected() || st.started_at.elapsed() >= Duration::from_secs(12))
                        {
                            boot_curtain::lift_curtain(st.cfg.window_pos);
                        }
                        if !st.vm.is_running() {
                            boot_curtain::lift_curtain(None);
                            unsafe { PostQuitMessage(0) };
                            return;
                        }
                        while let Some(ev) = st.bridge.try_recv_event() {
                            match ev {
                                BridgeEvent::GuestHello { .. } => {
                                    boot_curtain::lift_curtain(st.cfg.window_pos);
                                }
                                BridgeEvent::GuestClipText { text, hash } => {
                                    st.clip.apply_inbound_text(&text, hash);
                                }
                                BridgeEvent::GuestClipImage { png_b64, hash, .. } => {
                                    if let Ok(bytes) = B64.decode(&png_b64) {
                                        st.clip.apply_inbound_png(&bytes, hash);
                                    }
                                }
                                BridgeEvent::ResizeResult { .. } | BridgeEvent::GuestDisconnected => {}
                            }
                        }
                        if st.bridge.is_connected()
                            && let Some(outbound) = st.clip.poll_outbound() {
                                let _ = st.bridge.send(&outbound);
                            }
                    }
                });
                0
            }
            tray::WM_APP_TRAY => {
                let ev = lparam as u32;
                if ev == WM_RBUTTONUP {
                    STATE.with(|cell| {
                        if let Some(ref st) = *cell.borrow() {
                            st.tray.show_menu();
                        }
                    });
                } else if ev == WM_LBUTTONDBLCLK {
                    let q = close_guard::get_qemu_hwnd();
                    if !q.is_null() {
                        unsafe {
                            ShowWindow(q, SW_RESTORE);
                            SetForegroundWindow(q);
                        }
                    }
                }
                0
            }
            WM_COMMAND => {
                let cmd = wparam & 0xffff;
                STATE.with(|cell| {
                    if let Some(ref mut st) = *cell.borrow_mut() {
                        match cmd {
                            tray::IDM_SHOW_VM => {
                                let q = close_guard::get_qemu_hwnd();
                                if !q.is_null() {
                                    unsafe {
                                        ShowWindow(q, SW_RESTORE);
                                        SetForegroundWindow(q);
                                    }
                                }
                            }
                            tray::IDM_OPEN_SHARED => {
                                ui_dialogs::open_folder_in_explorer(&st.vm_cfg.shared_dir());
                            }
                            tray::IDM_LOGS => {
                                ui_dialogs::show_com1_log_window(
                                    hwnd,
                                    &st.vm_cfg.logs_dir().join("serial-com1.log"),
                                    &st.vm_cfg,
                                );
                            }
                            tray::IDM_COPY_BUG_REPORT => {
                                if let Ok(report) = export_sanitized_bug_report(&st.vm_cfg, 200) {
                                    ui_dialogs::copy_text_to_clipboard(&report);
                                    ui_dialogs::show_info(
                                        hwnd,
                                        "Try NT",
                                        "Sanitized bug report copied to clipboard (usernames and local paths redacted).",
                                    );
                                }
                            }
                            tray::IDM_SETTINGS
                                if ui_dialogs::show_settings_dialog(hwnd, &mut st.cfg) =>
                            {
                                ui_dialogs::show_info(
                                    hwnd,
                                    "Try NT — Settings Saved",
                                    "Settings saved. Hardware changes will take effect the next time LiberNT starts.",
                                );
                            }
                            tray::IDM_RESET_VM
                                if ui_dialogs::ask_yes_no(
                                    hwnd,
                                    "Factory Reset LiberNT",
                                    "Reset LiberNT to a clean factory state? All changes inside the VM will be discarded.",
                                ) => {
                                    perform_graceful_shutdown(st);
                                    let _ = create_or_reset_overlay(
                                        &st.vm_cfg.qemu_img_exe(),
                                        &st.vm_cfg.base_image,
                                        &st.vm_cfg.overlay_path(),
                                        Some(&st.vm_cfg.ovmf_vars_template()),
                                        Some(&st.vm_cfg.ovmf_vars_path()),
                                    );
                                    unsafe { PostQuitMessage(0) };
                                }
                            tray::IDM_ABOUT => ui_dialogs::show_about(hwnd),
                            tray::IDM_QUIT => {
                                perform_graceful_shutdown(st);
                                unsafe { PostQuitMessage(0) };
                            }
                            _ => {}
                        }
                    }
                });
                0
            }
            close_guard::WM_APP_CONFIRM_CLOSE => {
                if close_guard::confirm_graceful_shutdown() {
                    STATE.with(|cell| {
                        if let Some(ref mut st) = *cell.borrow_mut() {
                            perform_graceful_shutdown(st);
                        }
                    });
                    unsafe { PostQuitMessage(0) };
                }
                0
            }
            win_hooks::WM_APP_QEMU_RESIZED => {
                let (w, h) = (wparam as u32, lparam as u32);
                STATE.with(|cell| {
                    if let Some(ref mut st) = *cell.borrow_mut() {
                        st.cfg.initial_size = (w, h);
                        if st.bridge.is_connected() {
                            let _ = st.bridge.send(&Message::Resize {
                                width: w,
                                height: h,
                                dpi: 96,
                            });
                        }
                    }
                });
                0
            }
            win_hooks::WM_APP_QEMU_DESTROYED => {
                unsafe { PostQuitMessage(0) };
                0
            }
            WM_QUERYENDSESSION => {
                close_guard::register_shutdown_block_reason(hwnd);
                1
            }
            WM_ENDSESSION => {
                if wparam != 0 {
                    STATE.with(|cell| {
                        if let Some(ref mut st) = *cell.borrow_mut() {
                            perform_graceful_shutdown(st);
                        }
                    });
                }
                close_guard::clear_shutdown_block_reason(hwnd);
                0
            }
            WM_DESTROY => {
                unsafe {
                    KillTimer(hwnd, 1);
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    STATE.with(|cell| {
        *cell.borrow_mut() = Some(RuntimeState {
            cfg,
            vm_cfg,
            vm,
            bridge,
            clip: host_clip::HostClipboard::new(),
            tray: tray_icon,
            started_at: Instant::now(),
            shutting_down: false,
        });
    });

    unsafe { SetTimer(main_hwnd, 1, 200, None) };
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    STATE.with(|cell| {
        if let Some(ref mut st) = *cell.borrow_mut() {
            perform_graceful_shutdown(st);
        }
    });
    boot_curtain::lift_curtain(None);
}
