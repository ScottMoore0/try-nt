use std::fmt;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::cpu::{detect_host_cpu, probe_qemu_cpus, recommended_vcpus, whpx_cpu_candidates};
use crate::disk::create_or_reset_overlay;
use crate::qmp::QmpClient;

/// LiberNT HAL BSODs above 3584 MiB on 32-bit DMA devices (HalAllocateAdapterChannel).
pub const MAX_SAFE_RAM_MIB: u32 = 3072;
pub const DEFAULT_RAM_MIB: u32 = 2048;

#[derive(Debug)]
pub enum VmError {
    Io(std::io::Error),
    Qemu(String),
    Network(String),
    Integrity(String),
    Auth(String),
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmError::Io(e) => write!(f, "IO error: {e}"),
            VmError::Qemu(s) => write!(f, "QEMU error: {s}"),
            VmError::Network(s) => write!(f, "Network error: {s}"),
            VmError::Integrity(s) => write!(f, "Integrity error: {s}"),
            VmError::Auth(s) => write!(f, "Auth error: {s}"),
        }
    }
}

impl std::error::Error for VmError {}

impl From<std::io::Error> for VmError {
    fn from(e: std::io::Error) -> Self {
        VmError::Io(e)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetArch {
    Amd64,
    Arm64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayAdapter {
    BochsDisplayEdid,
    StdVga,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StorageBus {
    Nvme,
    Ahci,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BootFirmware {
    Uefi,
    Bios,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmConfig {
    pub arch: TargetArch,
    pub firmware: BootFirmware,
    pub display: DisplayAdapter,
    pub storage: StorageBus,
    pub ram_mib: u32,
    pub allow_unsafe_ram: bool,
    pub cpus: u32,
    pub initial_size: (u32, u32),
    pub data_dir: PathBuf,
    pub qemu_dir: PathBuf,
    pub base_image: PathBuf,
    pub image_tag: Option<String>,
    pub qmp_port: u16,
    pub agent_port: u16,
    pub headless: bool,
    pub cpu_override: Option<String>,
    pub dev_tools_dir: Option<PathBuf>,
}

impl VmConfig {
    pub fn default_for(data_dir: PathBuf, qemu_dir: PathBuf, base_image: PathBuf) -> Self {
        let cpu = detect_host_cpu();
        Self {
            arch: TargetArch::Amd64,
            firmware: BootFirmware::Uefi,
            display: DisplayAdapter::BochsDisplayEdid,
            storage: StorageBus::Nvme,
            ram_mib: DEFAULT_RAM_MIB,
            allow_unsafe_ram: false,
            cpus: recommended_vcpus(cpu.logical_cores),
            initial_size: (1280, 720),
            data_dir,
            qemu_dir,
            base_image,
            image_tag: None,
            qmp_port: 14447,
            agent_port: 14448,
            headless: false,
            cpu_override: None,
            dev_tools_dir: None,
        }
    }

    pub fn effective_ram_mib(&self) -> u32 {
        let min = 1024;
        if self.allow_unsafe_ram {
            self.ram_mib.max(min)
        } else {
            self.ram_mib.clamp(min, MAX_SAFE_RAM_MIB)
        }
    }

    pub fn base_dir(&self) -> PathBuf {
        self.data_dir.join("base")
    }
    pub fn state_dir(&self) -> PathBuf {
        self.data_dir.join("state")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
    pub fn shared_dir(&self) -> PathBuf {
        self.data_dir.join("Shared")
    }
    pub fn overlay_path(&self) -> PathBuf {
        self.state_dir().join("overlay.qcow2")
    }
    pub fn ovmf_vars_path(&self) -> PathBuf {
        self.state_dir().join("ovmf_vars.fd")
    }
    pub fn qemu_system_exe(&self) -> PathBuf {
        let bin = match self.arch {
            TargetArch::Amd64 => "qemu-system-x86_64.exe",
            TargetArch::Arm64 => "qemu-system-aarch64.exe",
        };
        self.qemu_dir.join(bin)
    }
    pub fn qemu_img_exe(&self) -> PathBuf {
        self.qemu_dir.join("qemu-img.exe")
    }
    pub fn ovmf_code_path(&self) -> PathBuf {
        self.qemu_dir.join("share").join("edk2-x86_64-code.fd")
    }
    pub fn ovmf_vars_template(&self) -> PathBuf {
        self.qemu_dir.join("share").join("edk2-i386-vars.fd")
    }

    pub fn build_qemu_args(&self, cpu_model: &str, kernel_irqchip_off: bool) -> Vec<String> {
        let mut args = Vec::with_capacity(48);
        args.extend(["-machine".into(), "q35".into()]);
        if cfg!(windows) {
            let accel = if kernel_irqchip_off {
                "whpx,kernel-irqchip=off"
            } else {
                "whpx"
            };
            args.extend(["-accel".into(), accel.into()]);
        }
        args.extend([
            "-name".into(),
            "Try NT".into(),
            "-cpu".into(),
            cpu_model.into(),
            "-smp".into(),
            self.cpus.clamp(1, 8).to_string(),
            "-m".into(),
            self.effective_ram_mib().to_string(),
            "-rtc".into(),
            "base=localtime".into(),
            "-drive".into(),
            format!(
                "id=sys,file={},format=qcow2,if=none",
                self.overlay_path().display()
            ),
        ]);

        if self.firmware == BootFirmware::Uefi {
            args.extend([
                "-drive".into(),
                format!(
                    "if=pflash,format=raw,readonly=on,file={}",
                    self.ovmf_code_path().display()
                ),
                "-drive".into(),
                format!(
                    "if=pflash,format=raw,file={}",
                    self.ovmf_vars_path().display()
                ),
            ]);
        }

        match self.storage {
            StorageBus::Nvme => {
                args.extend([
                    "-device".into(),
                    "nvme,drive=sys,serial=trynt0".into(),
                ]);
            }
            StorageBus::Ahci => {
                args.extend([
                    "-device".into(),
                    "ich9-ahci,id=ahci".into(),
                    "-device".into(),
                    "ide-hd,drive=sys,bus=ahci.0".into(),
                ]);
            }
        }

        match self.display {
            DisplayAdapter::BochsDisplayEdid => {
                let (w, h) = self.initial_size;
                args.extend([
                    "-vga".into(),
                    "none".into(),
                    "-device".into(),
                    format!("bochs-display,edid=on,xres={},yres={}", w.clamp(640, 1920), h.clamp(480, 1200)),
                ]);
            }
            DisplayAdapter::StdVga => {
                args.extend(["-vga".into(), "std".into()]);
            }
        }

        if self.headless {
            args.extend(["-display".into(), "none".into()]);
        } else {
            args.extend(["-display".into(), "sdl,window-close=off".into()]);
        }

        args.extend([
            "-device".into(),
            "qemu-xhci,id=xhci".into(),
            "-device".into(),
            "usb-tablet,bus=xhci.0".into(),
            "-device".into(),
            "usb-kbd,bus=xhci.0".into(),
            "-netdev".into(),
            "user,id=net0".into(),
            "-device".into(),
            "e1000,netdev=net0".into(),
            "-serial".into(),
            format!("file:{}", self.logs_dir().join("serial-com1.log").display()),
            "-qmp".into(),
            format!("tcp:127.0.0.1:{},server,nowait", self.qmp_port),
        ]);

        if let Some(tools) = &self.dev_tools_dir
            && tools.exists()
        {
            args.extend([
                "-drive".into(),
                format!(
                    "file=fat:ro:{},format=raw,if=none,id=tools,readonly=on",
                    tools.display()
                ),
                "-device".into(),
                "usb-storage,bus=xhci.0,drive=tools,removable=on".into(),
            ]);
        }
        args
    }
}

pub fn discover_qemu_dir(app_dir: &Path) -> Option<PathBuf> {
    let bundled = app_dir.join("qemu");
    if bundled.join("qemu-system-x86_64.exe").exists() {
        return Some(bundled);
    }
    let pf = PathBuf::from(r"C:\Program Files\qemu");
    if pf.join("qemu-system-x86_64.exe").exists() {
        return Some(pf);
    }
    None
}

pub struct VmHandle {
    child: Child,
    qmp_port: u16,
    cpu_model: String,
}

impl VmHandle {
    pub fn spawn(cfg: &VmConfig) -> Result<Self, VmError> {
        fs::create_dir_all(cfg.state_dir())?;
        fs::create_dir_all(cfg.logs_dir())?;
        fs::create_dir_all(cfg.shared_dir())?;

        if !cfg.overlay_path().exists() {
            create_or_reset_overlay(
                &cfg.qemu_img_exe(),
                &cfg.base_image,
                &cfg.overlay_path(),
                Some(&cfg.ovmf_vars_template()),
                Some(&cfg.ovmf_vars_path()),
            )?;
        } else if cfg.firmware == BootFirmware::Uefi && !cfg.ovmf_vars_path().exists() {
            fs::copy(cfg.ovmf_vars_template(), cfg.ovmf_vars_path())?;
        }

        let qemu_exe = cfg.qemu_system_exe();
        let cpu_model = if let Some(ref ov) = cfg.cpu_override {
            ov.clone()
        } else {
            let host = detect_host_cpu();
            let supported = probe_qemu_cpus(&qemu_exe);
            whpx_cpu_candidates(host.vendor, &supported)
                .into_iter()
                .next()
                .unwrap_or_else(|| "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+aes".into())
        };

        let args = cfg.build_qemu_args(&cpu_model, false);
        let stderr_file = File::create(cfg.logs_dir().join("qemu-stderr.log"))?;

        let mut cmd = Command::new(&qemu_exe);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr_file));

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd.spawn().map_err(|e| {
            VmError::Qemu(format!("failed to spawn {}: {e}", qemu_exe.display()))
        })?;
        Ok(Self {
            child,
            qmp_port: cfg.qmp_port,
            cpu_model,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn cpu_model(&self) -> &str {
        &self.cpu_model
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn qmp_connect(&self, timeout: Duration) -> Result<QmpClient, VmError> {
        QmpClient::connect(self.qmp_port, timeout).map_err(VmError::Io)
    }

    pub fn qmp_powerdown(&self) -> Result<(), VmError> {
        let mut qmp = self.qmp_connect(Duration::from_secs(3))?;
        qmp.system_powerdown().map_err(VmError::Io)
    }

    pub fn qmp_screendump(&self, ppm_path: &Path) -> Result<(), VmError> {
        let mut qmp = self.qmp_connect(Duration::from_secs(3))?;
        qmp.screendump(ppm_path).map_err(VmError::Io)
    }

    pub fn wait_exit_timeout(&mut self, timeout: Duration) -> Result<Option<i32>, VmError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(Some(status.code().unwrap_or(0)));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn kill(&mut self) -> Result<(), VmError> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_safe_ram_ceiling() {
        let mut cfg = VmConfig::default_for("d".into(), "q".into(), "b".into());
        cfg.ram_mib = 8192;
        assert_eq!(cfg.effective_ram_mib(), MAX_SAFE_RAM_MIB);
        cfg.allow_unsafe_ram = true;
        assert_eq!(cfg.effective_ram_mib(), 8192);
    }
}
