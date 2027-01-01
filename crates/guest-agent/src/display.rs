#[cfg(windows)]
pub fn current_screen_size() -> (u32, u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN).max(0) as u32,
            GetSystemMetrics(SM_CYSCREEN).max(0) as u32,
        )
    }
}

#[cfg(windows)]
pub fn enumerate_modes() -> Vec<(u32, u32)> {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, EnumDisplaySettingsW};
    let mut modes = Vec::new();
    let mut idx: u32 = 0;
    loop {
        let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        let ok = unsafe { EnumDisplaySettingsW(std::ptr::null(), idx, &mut dm) };
        if ok == 0 {
            break;
        }
        if dm.dmBitsPerPel >= 24 && dm.dmPelsWidth >= 640 && dm.dmPelsHeight >= 480 {
            let pair = (dm.dmPelsWidth, dm.dmPelsHeight);
            if !modes.contains(&pair) {
                modes.push(pair);
            }
        }
        idx += 1;
        if idx > 512 {
            break;
        }
    }
    modes.sort();
    modes
}

#[cfg(windows)]
pub fn set_resolution(req_w: u32, req_h: u32) -> (bool, (u32, u32), Vec<(u32, u32)>) {
    use windows_sys::Win32::Graphics::Gdi::{
        CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
        DM_BITSPERPEL, DM_PELSWIDTH, DM_PELSHEIGHT, EnumDisplaySettingsW,
    };

    let modes = enumerate_modes();
    let (target_w, target_h) = if modes.is_empty() {
        (req_w, req_h)
    } else {
        *modes
            .iter()
            .min_by_key(|&&(w, h)| {
                let dw = (w as i64 - req_w as i64).abs();
                let dh = (h as i64 - req_h as i64).abs();
                dw * dw + dh * dh
            })
            .unwrap()
    };

    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    // Try exact EnumDisplaySettingsW match first so frequency/flags match driver expectations.
    let mut found = false;
    let mut idx: u32 = 0;
    loop {
        let mut cand: DEVMODEW = unsafe { std::mem::zeroed() };
        cand.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if unsafe { EnumDisplaySettingsW(std::ptr::null(), idx, &mut cand) } == 0 {
            break;
        }
        if cand.dmPelsWidth == target_w && cand.dmPelsHeight == target_h && cand.dmBitsPerPel >= 24 {
            dm = cand;
            found = true;
            break;
        }
        idx += 1;
        if idx > 512 {
            break;
        }
    }
    if !found {
        dm.dmPelsWidth = target_w;
        dm.dmPelsHeight = target_h;
        dm.dmBitsPerPel = 32;
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL;
    } else {
        dm.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL;
    }

    let rc = unsafe {
        ChangeDisplaySettingsExW(
            std::ptr::null(),
            &dm,
            std::ptr::null_mut(),
            CDS_UPDATEREGISTRY,
            std::ptr::null(),
        )
    };
    let actual = current_screen_size();
    (rc == DISP_CHANGE_SUCCESSFUL, actual, modes)
}

#[cfg(not(windows))]
pub fn current_screen_size() -> (u32, u32) { (0, 0) }
#[cfg(not(windows))]
pub fn enumerate_modes() -> Vec<(u32, u32)> { Vec::new() }
#[cfg(not(windows))]
pub fn set_resolution(w: u32, h: u32) -> (bool, (u32, u32), Vec<(u32, u32)>) { (false, (w, h), Vec::new()) }
