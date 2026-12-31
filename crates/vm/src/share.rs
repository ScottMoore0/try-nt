use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use trynt_proto::messages::{MAX_SHARE_CHUNK, Message, ShareEntry, sanitize_rel_path};

pub struct ShareStore {
    root: PathBuf,
}

impl ShareStore {
    pub fn new(root: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&root)?;
        let canonical = fs::canonicalize(&root).unwrap_or(root);
        Ok(Self { root: canonical })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resolve(&self, rel: &str) -> Result<PathBuf, String> {
        let clean = sanitize_rel_path(rel).map_err(|e| e.to_string())?;
        let candidate = if clean.is_empty() {
            self.root.clone()
        } else {
            self.root.join(clean.replace('/', std::path::MAIN_SEPARATOR_STR))
        };
        // Reject symlink escape if parent or target already exists.
        if candidate.exists() {
            let real = fs::canonicalize(&candidate).map_err(|e| e.to_string())?;
            if !real.starts_with(&self.root) {
                return Err("path escapes shared root".into());
            }
        }
        Ok(candidate)
    }

    pub fn handle_message(&self, msg: &Message) -> Option<Message> {
        match msg {
            Message::ShareListReq { rel_path } => {
                let entries = self.list(rel_path).unwrap_or_default();
                Some(Message::ShareListResp {
                    rel_path: rel_path.clone(),
                    entries,
                })
            }
            Message::ShareReadReq { rel_path, offset, len } => {
                match self.read_chunk(rel_path, *offset, *len) {
                    Ok((data, eof)) => Some(Message::ShareReadResp {
                        rel_path: rel_path.clone(),
                        offset: *offset,
                        data_b64: B64.encode(data),
                        eof,
                        err: None,
                    }),
                    Err(e) => Some(Message::ShareReadResp {
                        rel_path: rel_path.clone(),
                        offset: *offset,
                        data_b64: String::new(),
                        eof: true,
                        err: Some(e),
                    }),
                }
            }
            Message::ShareWriteReq {
                rel_path,
                offset,
                data_b64,
                truncate,
            } => match self.write_chunk(rel_path, *offset, data_b64, *truncate) {
                Ok(()) => Some(Message::ShareWriteResp {
                    rel_path: rel_path.clone(),
                    ok: true,
                    err: None,
                }),
                Err(e) => Some(Message::ShareWriteResp {
                    rel_path: rel_path.clone(),
                    ok: false,
                    err: Some(e),
                }),
            },
            Message::ShareMkdirReq { rel_path } => {
                let res = self.resolve(rel_path).and_then(|p| fs::create_dir_all(p).map_err(|e| e.to_string()));
                Some(Message::Ack {
                    ok: res.is_ok(),
                    detail: res.err(),
                })
            }
            Message::ShareDeleteReq { rel_path } => {
                let res = self.delete(rel_path);
                Some(Message::Ack {
                    ok: res.is_ok(),
                    detail: res.err(),
                })
            }
            _ => None,
        }
    }

    pub fn list(&self, rel_path: &str) -> Result<Vec<ShareEntry>, String> {
        let dir = self.resolve(rel_path)?;
        let mut out = Vec::new();
        for ent in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let Ok(ent) = ent else { continue };
            let Ok(meta) = ent.metadata() else { continue };
            let modified_unix = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            out.push(ShareEntry {
                name: ent.file_name().to_string_lossy().to_string(),
                is_dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                modified_unix,
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    fn read_chunk(&self, rel_path: &str, offset: u64, len: u32) -> Result<(Vec<u8>, bool), String> {
        let path = self.resolve(rel_path)?;
        let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
        let total = f.metadata().map_err(|e| e.to_string())?.len();
        if offset >= total {
            return Ok((Vec::new(), true));
        }
        f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        let to_read = (len as usize).clamp(1, MAX_SHARE_CHUNK);
        let mut buf = vec![0u8; to_read];
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        buf.truncate(n);
        let eof = offset + (n as u64) >= total;
        Ok((buf, eof))
    }

    fn write_chunk(&self, rel_path: &str, offset: u64, data_b64: &str, truncate: bool) -> Result<(), String> {
        let path = self.resolve(rel_path)?;
        if path == self.root {
            return Err("cannot overwrite share root".into());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let bytes = B64.decode(data_b64).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_SHARE_CHUNK {
            return Err("chunk exceeds MAX_SHARE_CHUNK".into());
        }
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(truncate && offset == 0)
            .open(path)
            .map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
        Ok(())
    }

    fn delete(&self, rel_path: &str) -> Result<(), String> {
        let path = self.resolve(rel_path)?;
        if path == self.root {
            return Err("cannot delete share root".into());
        }
        if path.is_dir() {
            fs::remove_dir_all(path).map_err(|e| e.to_string())
        } else if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())
        } else {
            Ok(())
        }
    }
}
