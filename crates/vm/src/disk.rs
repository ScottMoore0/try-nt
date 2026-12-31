use std::fs;
use std::path::Path;
use std::process::Command;

use crate::runner::VmError;

pub fn detect_image_format(base: &Path) -> &'static str {
    if let Ok(mut f) = fs::File::open(base) {
        use std::io::Read;
        let mut magic = [0u8; 4];
        if f.read_exact(&mut magic).is_ok() && &magic == b"QFI\xfb" {
            return "qcow2";
        }
    }
    match base.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("qcow2") => "qcow2",
        _ => "raw",
    }
}

pub fn create_or_reset_overlay(
    qemu_img: &Path,
    base: &Path,
    overlay: &Path,
    ovmf_vars_src: Option<&Path>,
    ovmf_vars_dst: Option<&Path>,
) -> Result<(), VmError> {
    if !base.exists() {
        return Err(VmError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("base image not found: {}", base.display()),
        )));
    }
    if let Some(parent) = overlay.parent() {
        fs::create_dir_all(parent)?;
    }
    if overlay.exists() {
        fs::remove_file(overlay)?;
    }
    let fmt = detect_image_format(base);
    let out = Command::new(qemu_img)
        .args(["create", "-f", "qcow2", "-F", fmt, "-b"])
        .arg(base)
        .arg(overlay)
        .output()?;
    if !out.status.success() {
        return Err(VmError::Qemu(format!(
            "qemu-img create failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    if let (Some(src), Some(dst)) = (ovmf_vars_src, ovmf_vars_dst) {
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::copy(src, dst)?;
    }
    Ok(())
}
