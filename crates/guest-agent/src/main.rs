mod client;
mod clipboard;
mod display;
mod dns;
mod power;
mod share;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct AgentConfig {
    pub host_addr: String,
    pub share_dir: PathBuf,
    pub console_mode: bool,
    pub probe_mode: bool,
}

impl AgentConfig {
    fn from_args() -> Self {
        let mut cfg = Self {
            host_addr: "10.0.2.2:14448".into(),
            share_dir: PathBuf::from(r"C:\Users\Public\HostShared"),
            console_mode: false,
            probe_mode: false,
        };
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--console" => cfg.console_mode = true,
                "--probe" => {
                    cfg.console_mode = true;
                    cfg.probe_mode = true;
                }
                "--host" => {
                    if let Some(v) = args.next() {
                        cfg.host_addr = v;
                    }
                }
                "--share-dir" => {
                    if let Some(v) = args.next() {
                        cfg.share_dir = PathBuf::from(v);
                    }
                }
                _ => {}
            }
        }
        cfg
    }
}

fn main() {
    let cfg = AgentConfig::from_args();
    dns::ensure_slirp_dns();
    if cfg.probe_mode {
        run_probe(&cfg);
        return;
    }
    if cfg.console_mode {
        let stop = Arc::new(AtomicBool::new(false));
        client::run_loop(&cfg, stop);
        return;
    }
    #[cfg(windows)]
    {
        if !run_as_service() {
            let stop = Arc::new(AtomicBool::new(false));
            client::run_loop(&cfg, stop);
        }
    }
    #[cfg(not(windows))]
    {
        let stop = Arc::new(AtomicBool::new(false));
        client::run_loop(&cfg, stop);
    }
}

fn run_probe(cfg: &AgentConfig) {
    println!("PROBE_START host={}", cfg.host_addr);
    let cur = display::current_screen_size();
    let modes = display::enumerate_modes();
    println!("S6_CURRENT={:?} S6_MODES_COUNT={} SAMPLE={:?}", cur, modes.len(), &modes[..modes.len().min(8)]);

    let txt_ok = clipboard::write_text("TryNT-Probe-Text").is_ok()
        && clipboard::read_text().as_deref() == Ok("TryNT-Probe-Text");
    println!("S5_CLIP_TEXT={txt_ok}");

    let mut png_bytes = Vec::new();
    let dib_ok = {
        let mut p = Vec::new();
        // Minimal 1x1 red RGBA PNG generated via proto::dib roundtrip.
        let mut raw_dib = vec![0u8; 44];
        raw_dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        raw_dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        raw_dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        raw_dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        raw_dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        raw_dib[40..44].copy_from_slice(&[0, 0, 255, 255]);
        if let Ok((enc, _, _)) = trynt_proto::dib_to_png(&raw_dib) {
            png_bytes = enc;
        }
        if !png_bytes.is_empty()
            && let Ok((dib, _, _)) = trynt_proto::png_to_dib(&png_bytes) {
                p = dib;
            }
        !p.is_empty()
            && clipboard::write_dib(&p).is_ok()
            && clipboard::read_dib().map(|b| b.len() >= 44).unwrap_or(false)
    };
    println!("S5_CLIP_DIB={dib_ok}");

    let stop = Arc::new(AtomicBool::new(false));
    client::run_loop(cfg, stop);
}

#[cfg(windows)]
static SERVICE_STOP: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
static mut SERVICE_STATUS_HANDLE: windows_sys::Win32::System::Services::SERVICE_STATUS_HANDLE =
    std::ptr::null_mut();

#[cfg(windows)]
fn run_as_service() -> bool {
    use windows_sys::Win32::System::Services::{SERVICE_TABLE_ENTRYW, StartServiceCtrlDispatcherW};

    let mut name: Vec<u16> = "TryNTAgent".encode_utf16().chain(Some(0)).collect();
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: std::ptr::null_mut(),
            lpServiceProc: None,
        },
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) != 0 }
}

#[cfg(windows)]
unsafe extern "system" fn service_ctrl_handler(ctrl: u32) {
    use windows_sys::Win32::System::Services::{
        SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_STOP_PENDING,
    };
    if ctrl == SERVICE_CONTROL_STOP || ctrl == SERVICE_CONTROL_SHUTDOWN {
        SERVICE_STOP.store(true, Ordering::SeqCst);
        unsafe { report_service_status(SERVICE_STOP_PENDING, 0) };
    }
}

#[cfg(windows)]
unsafe fn report_service_status(state: u32, exit_code: u32) {
    use windows_sys::Win32::System::Services::{
        SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_RUNNING, SERVICE_STATUS,
        SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
    };
    let handle = unsafe { SERVICE_STATUS_HANDLE };
    if handle.is_null() {
        return;
    }
    let st = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        },
        dwWin32ExitCode: exit_code,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 2000,
    };
    unsafe { SetServiceStatus(handle, &st) };
}

#[cfg(windows)]
unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    use windows_sys::Win32::System::Services::{
        RegisterServiceCtrlHandlerW, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STOPPED,
    };
    let name: Vec<u16> = "TryNTAgent".encode_utf16().chain(Some(0)).collect();
    unsafe {
        SERVICE_STATUS_HANDLE = RegisterServiceCtrlHandlerW(name.as_ptr(), Some(service_ctrl_handler));
        report_service_status(SERVICE_START_PENDING, 0);
        report_service_status(SERVICE_RUNNING, 0);
    }
    let cfg = AgentConfig::from_args();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_watcher = Arc::clone(&stop);
    std::thread::spawn(move || {
        while !SERVICE_STOP.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        stop_watcher.store(true, Ordering::SeqCst);
    });
    client::run_loop(&cfg, stop);
    unsafe { report_service_status(SERVICE_STOPPED, 0) };
}
