use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use trynt_proto::messages::{MAX_SHARE_CHUNK, Message, ShareEntry, sanitize_rel_path};

/// Lightweight two-way directory mirror between guest `share_dir` and host `ShareStore` over `crates/proto`.
pub struct GuestShareSync {
    root: PathBuf,
    known_local: HashMap<String, (u64, u64)>, // rel_path -> (size, modified_unix)
    pending_reads: HashMap<String, Vec<u8>>,
}

impl GuestShareSync {
    pub fn new(root: PathBuf) -> Self {
        let _ = fs::create_dir_all(&root);
        Self {
            root,
            known_local: HashMap::new(),
            pending_reads: HashMap::new(),
        }
    }

    fn local_path(&self, rel: &str) -> Option<PathBuf> {
        let clean = sanitize_rel_path(rel).ok()?;
        if clean.is_empty() {
            return Some(self.root.clone());
        }
        Some(self.root.join(clean.replace('/', std::path::MAIN_SEPARATOR_STR)))
    }

    pub fn poll_local_uploads(&mut self, send: &mut dyn FnMut(&Message)) {
        let mut current = HashMap::new();
        self.scan_dir("", &mut current);
        for (rel, (size, mtime)) in &current {
            let changed = self
                .known_local
                .get(rel)
                .map(|&(os, om)| os != *size || om != *mtime)
                .unwrap_or(true);
            if changed
                && let Some(p) = self.local_path(rel)
                    && let Ok(mut f) = fs::File::open(p) {
                        let mut buf = vec![0u8; MAX_SHARE_CHUNK];
                        let mut offset = 0u64;
                        let mut first = true;
                        while let Ok(n) = f.read(&mut buf) {
                            if n == 0 && !first {
                                break;
                            }
                            send(&Message::ShareWriteReq {
                                rel_path: rel.clone(),
                                offset,
                                data_b64: B64.encode(&buf[..n]),
                                truncate: first,
                            });
                            first = false;
                            offset += n as u64;
                            if n == 0 {
                                break;
                            }
                        }
                    }
        }
        self.known_local = current;
    }

    fn scan_dir(&self, prefix: &str, out: &mut HashMap<String, (u64, u64)>) {
        let Some(dir) = self.local_path(prefix) else { return };
        let Ok(rd) = fs::read_dir(dir) else { return };
        for ent in rd.flatten() {
            let Ok(meta) = ent.metadata() else { continue };
            let name = ent.file_name().to_string_lossy().to_string();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if meta.is_dir() {
                self.scan_dir(&rel, out);
            } else {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                out.insert(rel, (meta.len(), mtime));
            }
        }
    }

    pub fn request_host_root(&self, send: &mut dyn FnMut(&Message)) {
        send(&Message::ShareListReq {
            rel_path: String::new(),
        });
    }

    pub fn on_host_message(&mut self, msg: &Message, send: &mut dyn FnMut(&Message)) {
        match msg {
            Message::ShareListResp { rel_path, entries } => {
                self.handle_list(rel_path, entries, send);
            }
            Message::ShareReadResp {
                rel_path,
                offset,
                data_b64,
                eof,
                err,
            } => {
                if err.is_some() {
                    self.pending_reads.remove(rel_path);
                    return;
                }
                let Ok(chunk) = B64.decode(data_b64) else {
                    self.pending_reads.remove(rel_path);
                    return;
                };
                let buf = self.pending_reads.entry(rel_path.clone()).or_default();
                if *offset == 0 {
                    buf.clear();
                }
                buf.extend_from_slice(&chunk);
                if *eof {
                    if let Some(data) = self.pending_reads.remove(rel_path)
                        && let Some(path) = self.local_path(rel_path) {
                            if let Some(parent) = path.parent() {
                                let _ = fs::create_dir_all(parent);
                            }
                            if let Ok(mut f) = OpenOptions::new()
                                .create(true)
                                .write(true)
                                .truncate(true)
                                .open(&path)
                            {
                                let _ = f.write_all(&data);
                                let _ = f.flush();
                                if let Ok(meta) = fs::metadata(&path) {
                                    let mtime = meta
                                        .modified()
                                        .ok()
                                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                        .map(|d| d.as_secs())
                                        .unwrap_or(0);
                                    self.known_local.insert(rel_path.clone(), (meta.len(), mtime));
                                }
                            }
                        }
                } else {
                    let next_off = *offset + chunk.len() as u64;
                    send(&Message::ShareReadReq {
                        rel_path: rel_path.clone(),
                        offset: next_off,
                        len: MAX_SHARE_CHUNK as u32,
                    });
                }
            }
            _ => {}
        }
    }

    fn handle_list(&mut self, prefix: &str, entries: &[ShareEntry], send: &mut dyn FnMut(&Message)) {
        for e in entries {
            let rel = if prefix.is_empty() {
                e.name.clone()
            } else {
                format!("{prefix}/{}", e.name)
            };
            if e.is_dir {
                if let Some(p) = self.local_path(&rel) {
                    let _ = fs::create_dir_all(p);
                }
                send(&Message::ShareListReq { rel_path: rel });
            } else if !self.pending_reads.contains_key(&rel) {
                let need_download = match self.local_path(&rel).and_then(|p| fs::metadata(p).ok()) {
                    Some(m) => {
                        let lm = m
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        m.len() != e.size || e.modified_unix > lm + 1
                    }
                    None => true,
                };
                if need_download {
                    self.pending_reads.insert(rel.clone(), Vec::new());
                    send(&Message::ShareReadReq {
                        rel_path: rel,
                        offset: 0,
                        len: MAX_SHARE_CHUNK as u32,
                    });
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn root(&self) -> &Path {
        &self.root
    }
}
