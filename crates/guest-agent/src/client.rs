use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use trynt_proto::messages::{Message, PROTO_VERSION, sha256_hex};
use trynt_proto::transport::{TcpTransport, Transport, write_message};

use crate::{AgentConfig, clipboard, display, power, share::GuestShareSync};

pub fn run_loop(cfg: &AgentConfig, stop: Arc<AtomicBool>) {
    let mut backoff = Duration::from_millis(250);
    while !stop.load(Ordering::SeqCst) {
        match TcpStream::connect(&cfg.host_addr) {
            Ok(stream) => {
                backoff = Duration::from_millis(250);
                if cfg.console_mode {
                    println!("AGENT_CONNECTED {}", cfg.host_addr);
                }
                let _ = handle_session(stream, cfg, Arc::clone(&stop));
            }
            Err(_) => {
                thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(5));
            }
        }
    }
}

fn handle_session(stream: TcpStream, cfg: &AgentConfig, stop: Arc<AtomicBool>) -> std::io::Result<()> {
    let mut transport = TcpTransport::new(stream)?;
    let writer = Arc::new(Mutex::new(transport.try_clone_writer()?));
    let session_done = Arc::new(AtomicBool::new(false));
    let last_clip_hash = Arc::new(Mutex::new(String::new()));

    let screen = display::current_screen_size();
    transport.send(&Message::Hello {
        proto: PROTO_VERSION,
        os: "LiberNT".into(),
        arch: std::env::consts::ARCH.into(),
        capabilities: vec![
            "clipboard_text".into(),
            "clipboard_png".into(),
            "resize".into(),
            "share_sync".into(),
            "shutdown".into(),
        ],
        screen: Some(screen),
    })?;

    // Background clipboard & share-upload poller thread.
    let share_sync = Arc::new(Mutex::new(GuestShareSync::new(cfg.share_dir.clone())));
    {
        let writer_c = Arc::clone(&writer);
        let stop_c = Arc::clone(&stop);
        let done_c = Arc::clone(&session_done);
        let hash_c = Arc::clone(&last_clip_hash);
        let share_c = Arc::clone(&share_sync);
        thread::spawn(move || {
            let mut last_seq = clipboard::sequence_number();
            let mut clip_seq: u64 = 1;
            let mut last_share = Instant::now() - Duration::from_secs(10);
            while !stop_c.load(Ordering::SeqCst) && !done_c.load(Ordering::SeqCst) {
                let seq = clipboard::sequence_number();
                if seq != last_seq {
                    last_seq = seq;
                    if let Ok(text) = clipboard::read_text() {
                        let h = sha256_hex(text.as_bytes());
                        let is_new = hash_c.lock().map(|g| *g != h).unwrap_or(true);
                        if is_new {
                            if let Ok(mut g) = hash_c.lock() {
                                *g = h.clone();
                            }
                            if let Ok(mut w) = writer_c.lock() {
                                let _ = write_message(
                                    &mut *w,
                                    &Message::ClipText {
                                        text,
                                        hash: h,
                                        seq: clip_seq,
                                    },
                                );
                                clip_seq += 1;
                            }
                        }
                    } else if let Ok(dib) = clipboard::read_dib()
                        && let Ok((png_bytes, width, height)) = trynt_proto::dib_to_png(&dib) {
                            let h = sha256_hex(&png_bytes);
                            let is_new = hash_c.lock().map(|g| *g != h).unwrap_or(true);
                            if is_new {
                                if let Ok(mut g) = hash_c.lock() {
                                    *g = h.clone();
                                }
                                if let Ok(mut w) = writer_c.lock() {
                                    let _ = write_message(
                                        &mut *w,
                                        &Message::ClipImage {
                                            png_b64: B64.encode(&png_bytes),
                                            hash: h,
                                            width,
                                            height,
                                            seq: clip_seq,
                                        },
                                    );
                                    clip_seq += 1;
                                }
                            }
                        }
                }

                if last_share.elapsed() >= Duration::from_millis(1500) {
                    last_share = Instant::now();
                    if let Ok(mut sync) = share_c.lock() {
                        let mut send_fn = |m: &Message| {
                            if let Ok(mut w) = writer_c.lock() {
                                let _ = write_message(&mut *w, m);
                            }
                        };
                        sync.request_host_root(&mut send_fn);
                        sync.poll_local_uploads(&mut send_fn);
                    }
                }
                thread::sleep(Duration::from_millis(150));
            }
        });
    }

    while !stop.load(Ordering::SeqCst) {
        match transport.recv() {
            Ok(msg) => match msg {
                Message::Ping { seq } => {
                    if let Ok(mut w) = writer.lock() {
                        let _ = write_message(&mut *w, &Message::Pong { seq });
                    }
                }
                Message::ClipText { text, hash, .. } => {
                    if let Ok(mut g) = last_clip_hash.lock() {
                        *g = hash;
                    }
                    let _ = clipboard::write_text(&text);
                }
                Message::ClipImage { png_b64, hash, .. } => {
                    if let Ok(png_bytes) = B64.decode(&png_b64)
                        && let Ok((dib, _, _)) = trynt_proto::png_to_dib(&png_bytes) {
                            if let Ok(mut g) = last_clip_hash.lock() {
                                *g = hash;
                            }
                            let _ = clipboard::write_dib(&dib);
                        }
                }
                Message::Resize { width, height, .. } => {
                    let (ok, actual, supported) = display::set_resolution(width, height);
                    if let Ok(mut w) = writer.lock() {
                        let _ = write_message(
                            &mut *w,
                            &Message::ResizeResult {
                                ok,
                                actual,
                                supported,
                            },
                        );
                    }
                }
                Message::Shutdown => {
                    if let Ok(mut w) = writer.lock() {
                        let _ = write_message(
                            &mut *w,
                            &Message::Ack {
                                ok: true,
                                detail: Some("shutting down".into()),
                            },
                        );
                    }
                    power::shutdown_guest();
                    break;
                }
                other @ (Message::ShareListResp { .. } | Message::ShareReadResp { .. }) => {
                    if let Ok(mut sync) = share_sync.lock() {
                        let mut send_fn = |m: &Message| {
                            if let Ok(mut w) = writer.lock() {
                                let _ = write_message(&mut *w, m);
                            }
                        };
                        sync.on_host_message(&other, &mut send_fn);
                    }
                }
                _ => {}
            },
            Err(_) => break,
        }
    }

    session_done.store(true, Ordering::SeqCst);
    Ok(())
}
