use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::runner::{TargetArch, VmError};

pub const OFFICIAL_RELEASES_API: &str = "https://api.github.com/repos/LiberNT/LiberNT/releases?per_page=15";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReleaseChannel {
    OfficialLiberNT,
    PrebakedTryNT,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageRelease {
    pub tag: String,
    pub asset_name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub channel: ReleaseChannel,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

pub fn fetch_latest_official_release(arch: TargetArch) -> Result<ImageRelease, VmError> {
    let prefix = match arch {
        TargetArch::Amd64 => "LiberNT-img-clang-amd64-",
        TargetArch::Arm64 => "LiberNT-img-clang-arm64-",
    };
    let mut resp = ureq::get(OFFICIAL_RELEASES_API)
        .header("User-Agent", "TryNT/0.1")
        .call()
        .map_err(|e| VmError::Network(e.to_string()))?;
    let raw = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| VmError::Network(e.to_string()))?;
    let releases: Vec<GhRelease> =
        serde_json::from_str(&raw).map_err(|e| VmError::Network(e.to_string()))?;
    for rel in releases {
        for asset in rel.assets {
            if asset.name.starts_with(prefix) && asset.name.ends_with(".zip") {
                return Ok(ImageRelease {
                    tag: rel.tag_name,
                    asset_name: asset.name,
                    download_url: asset.browser_download_url,
                    size_bytes: asset.size,
                    sha256: None,
                    channel: ReleaseChannel::OfficialLiberNT,
                });
            }
        }
    }
    Err(VmError::Network(format!(
        "no official LiberNT release asset matching {prefix}*.zip found"
    )))
}

/// Streams release archive to disk with SHA-256 verification and extracts `.img` or `.qcow2`.
pub fn download_and_prepare_image<F>(
    release: &ImageRelease,
    base_dir: &Path,
    mut on_progress: F,
) -> Result<PathBuf, VmError>
where
    F: FnMut(u64, u64),
{
    fs::create_dir_all(base_dir)?;
    let archive_path = base_dir.join(&release.asset_name);
    let tmp_path = base_dir.join(format!("{}.part", release.asset_name));

    let mut resp = ureq::get(&release.download_url)
        .header("User-Agent", "TryNT/0.1")
        .call()
        .map_err(|e| VmError::Network(e.to_string()))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(release.size_bytes);

    let mut reader = resp.body_mut().as_reader();
    let mut out = File::create(&tmp_path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut downloaded = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        on_progress(downloaded, total);
    }
    out.flush()?;
    drop(out);

    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if let Some(expected) = &release.sha256
        && !digest.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(&tmp_path);
            return Err(VmError::Integrity(format!(
                "SHA-256 mismatch: expected {expected}, got {digest}"
            )));
        }
    fs::rename(&tmp_path, &archive_path)?;

    let out_img = if release.asset_name.ends_with(".qcow2.zst") {
        let dst = base_dir.join(format!("libernt-{}.qcow2", sanitize_tag(&release.tag)));
        let src = File::open(&archive_path)?;
        let mut dec = zstd::stream::Decoder::new(src)?;
        let mut dst_f = File::create(&dst)?;
        io::copy(&mut dec, &mut dst_f)?;
        let _ = fs::remove_file(&archive_path);
        dst
    } else if release.asset_name.ends_with(".zip") {
        let dst = base_dir.join(format!("libernt-{}.img", sanitize_tag(&release.tag)));
        let src = File::open(&archive_path)?;
        let mut zip = zip::ZipArchive::new(src).map_err(|e| VmError::Integrity(e.to_string()))?;
        let mut extracted = false;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| VmError::Integrity(e.to_string()))?;
            let name = entry
                .name()
                .map_err(|e| VmError::Integrity(e.to_string()))?
                .to_lowercase();
            if name.ends_with(".img") || name.ends_with(".qcow2") {
                let mut dst_f = File::create(&dst)?;
                io::copy(&mut entry, &mut dst_f)?;
                extracted = true;
                break;
            }
        }
        let _ = fs::remove_file(&archive_path);
        if !extracted {
            return Err(VmError::Integrity("zip contained no .img or .qcow2 entry".into()));
        }
        dst
    } else {
        archive_path
    };

    Ok(out_img)
}

fn sanitize_tag(tag: &str) -> String {
    tag.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_' { c } else { '_' })
        .collect()
}
