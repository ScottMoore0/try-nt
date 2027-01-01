#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WhpxStatus {
    Available,
    NotEnabled(String),
    Unsupported(String),
}

impl WhpxStatus {
    pub fn is_available(&self) -> bool {
        matches!(self, WhpxStatus::Available)
    }
}

#[cfg(windows)]
pub fn check_whpx() -> WhpxStatus {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

    unsafe {
        let lib = LoadLibraryA(c"WinHvPlatform.dll".as_ptr() as *const u8);
        if lib.is_null() {
            return WhpxStatus::NotEnabled(
                "Windows Hypervisor Platform (WHPX) is not enabled.".into(),
            );
        }
        type GetCapFn = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
        let sym = GetProcAddress(lib, c"WHvGetCapability".as_ptr() as *const u8);
        let status = if let Some(func) = sym {
            let get_cap: GetCapFn = std::mem::transmute(func);
            let mut present: u64 = 0;
            let mut written: u32 = 0;
            // WHvCapabilityCodeHypervisorPresent = 0x00000000
            let hr = get_cap(0, (&mut present as *mut u64).cast(), 8, &mut written);
            if hr >= 0 && (present & 1) != 0 {
                WhpxStatus::Available
            } else {
                WhpxStatus::NotEnabled(format!(
                    "Hypervisor not active (HRESULT=0x{:08x}, present={present}). Enable Windows Hypervisor Platform and hardware virtualization (AMD-V / Intel VT-x) in BIOS.",
                    hr as u32
                ))
            }
        } else {
            WhpxStatus::Unsupported("WinHvPlatform.dll missing WHvGetCapability".into())
        };
        FreeLibrary(lib);
        status
    }
}

#[cfg(not(windows))]
pub fn check_whpx() -> WhpxStatus {
    WhpxStatus::Unsupported("WHPX is Windows-only".into())
}

#[cfg(windows)]
pub fn launch_enable_whpx_uac() -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }
    let verb = wide("runas");
    let file = wide("dism.exe");
    let params = wide("/Online /Enable-Feature /FeatureName:HypervisorPlatform /All /NoRestart");
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (rc as isize) <= 32 {
        return Err(std::io::Error::other(format!(
            "ShellExecuteW failed with code {}",
            rc as isize
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn launch_enable_whpx_uac() -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "WHPX enablement is Windows-only",
    ))
}
