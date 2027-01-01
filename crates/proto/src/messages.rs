use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const PROTO_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_SHARE_CHUNK: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_unix: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShareEventKind {
    Upsert,
    Delete,
    Mkdir,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Hello {
        proto: u32,
        os: String,
        arch: String,
        capabilities: Vec<String>,
        #[serde(default)]
        screen: Option<(u32, u32)>,
    },
    Ping {
        seq: u64,
    },
    Pong {
        seq: u64,
    },
    ClipText {
        text: String,
        hash: String,
        seq: u64,
    },
    ClipImage {
        png_b64: String,
        hash: String,
        width: u32,
        height: u32,
        seq: u64,
    },
    Resize {
        width: u32,
        height: u32,
        dpi: u32,
    },
    ResizeResult {
        ok: bool,
        actual: (u32, u32),
        supported: Vec<(u32, u32)>,
    },
    ShareListReq {
        rel_path: String,
    },
    ShareListResp {
        rel_path: String,
        entries: Vec<ShareEntry>,
    },
    ShareReadReq {
        rel_path: String,
        offset: u64,
        len: u32,
    },
    ShareReadResp {
        rel_path: String,
        offset: u64,
        data_b64: String,
        eof: bool,
        #[serde(default)]
        err: Option<String>,
    },
    ShareWriteReq {
        rel_path: String,
        offset: u64,
        data_b64: String,
        truncate: bool,
    },
    ShareWriteResp {
        rel_path: String,
        ok: bool,
        #[serde(default)]
        err: Option<String>,
    },
    ShareMkdirReq {
        rel_path: String,
    },
    ShareDeleteReq {
        rel_path: String,
    },
    ShareEvent {
        kind: ShareEventKind,
        rel_path: String,
    },
    Shutdown,
    Ack {
        ok: bool,
        #[serde(default)]
        detail: Option<String>,
    },
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let d = h.finalize();
    let mut s = String::with_capacity(64);
    for b in d {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Rejects absolute paths, drive prefixes, NUL bytes, and `..` traversal components.
pub fn sanitize_rel_path(raw: &str) -> Result<String, &'static str> {
    if raw.contains('\0') {
        return Err("nul byte in path");
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err("absolute or drive-qualified path");
    }
    let mut parts = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err("parent traversal forbidden");
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_path_guard() {
        let m = Message::Hello {
            proto: PROTO_VERSION,
            os: "LiberNT".into(),
            arch: "amd64".into(),
            capabilities: vec!["clipboard".into(), "resize".into(), "share".into()],
            screen: Some((1280, 720)),
        };
        let raw = serde_json::to_string(&m).unwrap();
        let dec: Message = serde_json::from_str(&raw).unwrap();
        assert_eq!(m, dec);
        assert_eq!(sanitize_rel_path("a\\b/./c.txt").unwrap(), "a/b/c.txt");
        assert!(sanitize_rel_path("../secret").is_err());
        assert!(sanitize_rel_path("C:\\Windows").is_err());
        assert!(sanitize_rel_path("/etc/passwd").is_err());
    }
}
