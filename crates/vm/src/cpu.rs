use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuVendor {
    Amd,
    Intel,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct HostCpuInfo {
    pub vendor: CpuVendor,
    pub logical_cores: u32,
}

pub fn detect_host_cpu() -> HostCpuInfo {
    let logical_cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);
    let vendor = detect_vendor();
    HostCpuInfo {
        vendor,
        logical_cores,
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn detect_vendor() -> CpuVendor {
    #[cfg(target_arch = "x86_64")]
    let r = std::arch::x86_64::__cpuid(0);
    #[cfg(target_arch = "x86")]
    let r = std::arch::x86::__cpuid(0);
    let mut b = [0u8; 12];
    b[0..4].copy_from_slice(&r.ebx.to_le_bytes());
    b[4..8].copy_from_slice(&r.edx.to_le_bytes());
    b[8..12].copy_from_slice(&r.ecx.to_le_bytes());
    match &b {
        b"AuthenticAMD" => CpuVendor::Amd,
        b"GenuineIntel" => CpuVendor::Intel,
        _ => CpuVendor::Unknown,
    }
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn detect_vendor() -> CpuVendor {
    CpuVendor::Unknown
}

pub fn recommended_vcpus(host_logical: u32) -> u32 {
    (host_logical / 2).clamp(2, 4)
}

pub fn probe_qemu_cpus(qemu_exe: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(res) = Command::new(qemu_exe).args(["-cpu", "help"]).output() else {
        return out;
    };
    let text = String::from_utf8_lossy(&res.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Available") || trimmed.starts_with("Recognized") {
            continue;
        }
        if let Some(tok) = trimmed.split_whitespace().next() {
            out.insert(tok.to_string());
        }
    }
    out
}

/// Never returns `-cpu host` or `-cpu max` under WHPX (can wedge QEMU on modern CPUs).
pub fn whpx_cpu_candidates(vendor: CpuVendor, supported: &HashSet<String>) -> Vec<String> {
    let preferred: &[&str] = match vendor {
        CpuVendor::Amd => &[
            "EPYC-Genoa-v2",
            "EPYC-Milan-v3",
            "EPYC-Rome-v5",
            "EPYC-Turin-v1",
            "EPYC-v4",
        ],
        CpuVendor::Intel => &[
            "GraniteRapids-v2",
            "SapphireRapids-v3",
            "Icelake-Server-v7",
            "Cascadelake-Server-v5",
            "Skylake-Client-v4",
        ],
        CpuVendor::Unknown => &[],
    };
    let mut list: Vec<String> = preferred
        .iter()
        .filter(|m| supported.is_empty() || supported.contains(**m))
        .map(|s| (*s).to_string())
        .collect();
    list.push("qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+aes".to_string());
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_suggests_host_or_max() {
        let sup: HashSet<String> = ["EPYC-Genoa-v2", "EPYC-Milan-v3", "Skylake-Client-v4"]
            .into_iter()
            .map(String::from)
            .collect();
        let amd = whpx_cpu_candidates(CpuVendor::Amd, &sup);
        assert_eq!(amd[0], "EPYC-Genoa-v2");
        assert!(amd.iter().all(|c| c != "host" && c != "max"));
        assert!(amd.last().unwrap().starts_with("qemu64,"));
    }
}
