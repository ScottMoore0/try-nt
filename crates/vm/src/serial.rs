use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use crate::runner::{VmConfig, VmError};

pub struct Com1RingBuffer {
    inner: Arc<Mutex<VecDeque<String>>>,
    max_lines: usize,
}

impl Com1RingBuffer {
    pub fn new(max_lines: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(VecDeque::with_capacity(max_lines.min(4096)))),
            max_lines: max_lines.max(64),
        }
    }

    pub fn push_line(&self, line: String) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.len() >= self.max_lines {
                guard.pop_front();
            }
            guard.push_back(line);
        }
    }

    pub fn snapshot(&self, max_tail: usize) -> Vec<String> {
        let Ok(guard) = self.inner.lock() else {
            return Vec::new();
        };
        let skip = guard.len().saturating_sub(max_tail);
        guard.iter().skip(skip).cloned().collect()
    }

    pub fn clone_handle(&self) -> Arc<Mutex<VecDeque<String>>> {
        Arc::clone(&self.inner)
    }

    pub fn spawn_file_tailer(&self, path: &Path) -> thread::JoinHandle<()> {
        let path = path.to_path_buf();
        let inner = Arc::clone(&self.inner);
        let max_lines = self.max_lines;
        thread::spawn(move || {
            let mut offset = 0u64;
            for _ in 0..30 {
                if path.exists() {
                    break;
                }
                thread::sleep(std::time::Duration::from_millis(200));
            }
            loop {
                if let Ok(f) = File::open(&path) {
                    use std::io::{Seek, SeekFrom};
                    let mut f = f;
                    if f.seek(SeekFrom::Start(offset)).is_ok() {
                        let mut reader = BufReader::new(f);
                        let mut line = String::new();
                        loop {
                            line.clear();
                            match reader.read_line(&mut line) {
                                Ok(0) => break,
                                Ok(n) => {
                                    offset += n as u64;
                                    let trimmed = line.trim_end_matches(['\r', '\n']).to_string();
                                    if let Ok(mut g) = inner.lock() {
                                        if g.len() >= max_lines {
                                            g.pop_front();
                                        }
                                        g.push_back(trimmed);
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
                thread::sleep(std::time::Duration::from_millis(250));
            }
        })
    }
}

/// Redacts current Windows username and home/data paths before exporting upstream bug reports.
pub fn sanitize_bug_text(input: &str, extra_redact: &[String]) -> String {
    let mut out = input.to_string();
    for env_key in ["USERPROFILE", "HOME", "LOCALAPPDATA", "APPDATA"] {
        if let Ok(val) = std::env::var(env_key)
            && val.len() >= 3 {
                out = out.replace(&val, "<USER_DIR>");
                out = out.replace(&val.replace('\\', "/"), "<USER_DIR>");
            }
    }
    if let Ok(user) = std::env::var("USERNAME").or_else(|_| std::env::var("USER"))
        && user.len() >= 2 {
            out = out.replace(&format!("\\Users\\{user}"), "\\Users\\<USER>");
            out = out.replace(&format!("/Users/{user}"), "/Users/<USER>");
            out = out.replace(&format!("/home/{user}"), "/home/<USER>");
        }
    for item in extra_redact {
        if item.len() >= 3 {
            out = out.replace(item, "<DATA_DIR>");
        }
    }
    out
}

pub fn export_sanitized_bug_report(cfg: &VmConfig, com1_tail_lines: usize) -> Result<String, VmError> {
    let com1_path = cfg.logs_dir().join("serial-com1.log");
    let stderr_path = cfg.logs_dir().join("qemu-stderr.log");
    let com1_raw = std::fs::read_to_string(&com1_path).unwrap_or_default();
    let stderr_raw = std::fs::read_to_string(&stderr_path).unwrap_or_default();
    let lines: Vec<&str> = com1_raw.lines().collect();
    let start = lines.len().saturating_sub(com1_tail_lines);
    let tail = lines[start..].join("\n");

    let cpu_info = crate::cpu::detect_host_cpu();
    let whpx = crate::whpx::check_whpx();
    let report = format!(
        "# Try NT Bug Report (Sanitized)\n\
         - App Version: {}\n\
         - Target Arch: {:?}\n\
         - Firmware: {:?}\n\
         - Display: {:?}\n\
         - Storage: {:?}\n\
         - RAM: {} MiB, vCPUs: {}\n\
         - Host CPU: {:?} ({} logical cores)\n\
         - WHPX Status: {:?}\n\
         - Image Tag: {}\n\n\
         ## QEMU Stderr\n```\n{}\n```\n\n\
         ## COM1 Serial Tail (last {} lines)\n```\n{}\n```\n",
        env!("CARGO_PKG_VERSION"),
        cfg.arch,
        cfg.firmware,
        cfg.display,
        cfg.storage,
        cfg.ram_mib,
        cfg.cpus,
        cpu_info.vendor,
        cpu_info.logical_cores,
        whpx,
        cfg.image_tag.as_deref().unwrap_or("local/untagged"),
        stderr_raw.trim(),
        lines.len().saturating_sub(start),
        tail
    );
    Ok(sanitize_bug_text(
        &report,
        &[cfg.data_dir.to_string_lossy().to_string()],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_paths() {
        let s = sanitize_bug_text("Failed at C:\\SecretData\\state\\overlay.qcow2", &["C:\\SecretData".into()]);
        assert!(!s.contains("SecretData"));
        assert!(s.contains("<DATA_DIR>"));
    }
}
