use std::fs;
use std::path::PathBuf;

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use trynt_vm::{BootFirmware, DisplayAdapter, StorageBus, TargetArch, VmConfig};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub data_dir: PathBuf,
    pub base_image: Option<PathBuf>,
    pub image_tag: Option<String>,
    pub ram_mib: u32,
    pub cpus: u32,
    pub firmware: BootFirmware,
    pub display: DisplayAdapter,
    pub storage: StorageBus,
    pub share_enabled: bool,
    #[serde(default)]
    pub attach_guest_tools: bool,
    pub initial_size: (u32, u32),
    pub window_pos: Option<(i32, i32, i32, i32)>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let data_dir = ProjectDirs::from("org", "TryNT", "TryNT")
            .map(|p| p.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(r"C:\TryNT"));
        let logical = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(4);
        Self {
            data_dir,
            base_image: None,
            image_tag: None,
            ram_mib: 2048,
            cpus: (logical / 2).clamp(2, 4),
            firmware: BootFirmware::Uefi,
            display: DisplayAdapter::BochsDisplayEdid,
            storage: StorageBus::Nvme,
            share_enabled: true,
            attach_guest_tools: true,
            initial_size: (1280, 720),
            window_pos: None,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        ProjectDirs::from("org", "TryNT", "TryNT")
            .map(|p| p.config_dir().join("config.json"))
            .unwrap_or_else(|| PathBuf::from("trynt-config.json"))
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(cfg) = serde_json::from_str::<Self>(&raw) {
                return cfg;
            }
        Self::default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::config_path();
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        let raw = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(path, raw)
    }

    pub fn to_vm_config(&self, qemu_dir: PathBuf, dev_tools_dir: Option<PathBuf>) -> VmConfig {
        let base = self
            .base_image
            .clone()
            .unwrap_or_else(|| self.data_dir.join("base").join("libernt.img"));
        VmConfig {
            arch: TargetArch::Amd64,
            firmware: self.firmware,
            display: self.display,
            storage: self.storage,
            ram_mib: self.ram_mib,
            allow_unsafe_ram: false,
            cpus: self.cpus,
            initial_size: self.initial_size,
            data_dir: self.data_dir.clone(),
            qemu_dir,
            base_image: base,
            image_tag: self.image_tag.clone(),
            qmp_port: 14447,
            agent_port: 14448,
            headless: false,
            cpu_override: None,
            dev_tools_dir,
        }
    }
}
