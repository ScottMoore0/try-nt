use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use trynt_proto::messages::Message;
use trynt_proto::transport::{TcpTransport, Transport, write_message};

use crate::share::ShareStore;
use crate::tcp_auth::verify_peer_pid;

#[derive(Debug, Clone)]
pub enum BridgeEvent {
    GuestHello {
        os: String,
        arch: String,
        capabilities: Vec<String>,
        screen: Option<(u32, u32)>,
    },
    GuestDisconnected,
    GuestClipText {
        text: String,
        hash: String,
    },
    GuestClipImage {
        png_b64: String,
        hash: String,
        width: u32,
        height: u32,
    },
    ResizeResult {
        ok: bool,
        actual: (u32, u32),
        supported: Vec<(u32, u32)>,
    },
}

#[derive(Debug, Clone)]
pub enum BridgeCommand {
    Send(Message),
}

pub struct HostBridge {
    port: u16,
    expected_pid: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    active_writer: Arc<Mutex<Option<TcpStream>>>,
    events_rx: Receiver<BridgeEvent>,
}

impl HostBridge {
    pub fn start(port: u16, share_root: PathBuf, require_pid_auth: bool) -> std::io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))?;
        let bound_port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;

        let share = Arc::new(ShareStore::new(share_root)?);
        let expected_pid = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let connected = Arc::new(AtomicBool::new(false));
        let active_writer: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let (tx, rx) = mpsc::channel();

        let expected_pid_c = Arc::clone(&expected_pid);
        let stop_c = Arc::clone(&stop);
        let connected_c = Arc::clone(&connected);
        let writer_c = Arc::clone(&active_writer);
        thread::spawn(move || {
            accept_loop(
                listener,
                bound_port,
                share,
                expected_pid_c,
                require_pid_auth,
                stop_c,
                connected_c,
                writer_c,
                tx,
            );
        });

        Ok(Self {
            port: bound_port,
            expected_pid,
            stop,
            connected,
            active_writer,
            events_rx: rx,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn set_qemu_pid(&self, pid: u32) {
        self.expected_pid.store(pid, Ordering::SeqCst);
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub fn send(&self, msg: &Message) -> std::io::Result<()> {
        let mut guard = self
            .active_writer
            .lock()
            .map_err(|_| std::io::Error::other("writer lock poisoned"))?;
        if let Some(ref mut stream) = *guard {
            write_message(stream, msg)
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "guest agent not connected",
            ))
        }
    }

    pub fn try_recv_event(&self) -> Option<BridgeEvent> {
        self.events_rx.try_recv().ok()
    }

    pub fn recv_event_timeout(&self, timeout: Duration) -> Option<BridgeEvent> {
        self.events_rx.recv_timeout(timeout).ok()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut g) = self.active_writer.lock()
            && let Some(s) = g.take() {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
    }
}

impl Drop for HostBridge {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn accept_loop(
    listener: TcpListener,
    bound_port: u16,
    share: Arc<ShareStore>,
    expected_pid: Arc<AtomicU32>,
    require_pid_auth: bool,
    stop: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    active_writer: Arc<Mutex<Option<TcpStream>>>,
    tx: Sender<BridgeEvent>,
) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, peer)) => {
                let pid = expected_pid.load(Ordering::SeqCst);
                if require_pid_auth && pid != 0 {
                    match verify_peer_pid(bound_port, peer.port(), pid) {
                        Ok(true) => {}
                        _ => {
                            drop(stream);
                            continue;
                        }
                    }
                }
                let _ = stream.set_nonblocking(false);
                let Ok(mut transport) = TcpTransport::new(stream) else {
                    continue;
                };
                if let Ok(w) = transport.try_clone_writer()
                    && let Ok(mut g) = active_writer.lock() {
                        *g = Some(w);
                    }
                connected.store(true, Ordering::SeqCst);
                while !stop.load(Ordering::SeqCst) {
                    match transport.recv() {
                        Ok(msg) => {
                            if let Some(resp) = share.handle_message(&msg) {
                                let _ = transport.send(&resp);
                                continue;
                            }
                            match msg {
                                Message::Hello {
                                    os,
                                    arch,
                                    capabilities,
                                    screen,
                                    ..
                                } => {
                                    let _ = tx.send(BridgeEvent::GuestHello {
                                        os,
                                        arch,
                                        capabilities,
                                        screen,
                                    });
                                }
                                Message::Ping { seq } => {
                                    let _ = transport.send(&Message::Pong { seq });
                                }
                                Message::ClipText { text, hash, .. } => {
                                    let _ = tx.send(BridgeEvent::GuestClipText { text, hash });
                                }
                                Message::ClipImage {
                                    png_b64,
                                    hash,
                                    width,
                                    height,
                                    ..
                                } => {
                                    let _ = tx.send(BridgeEvent::GuestClipImage {
                                        png_b64,
                                        hash,
                                        width,
                                        height,
                                    });
                                }
                                Message::ResizeResult {
                                    ok,
                                    actual,
                                    supported,
                                } => {
                                    let _ = tx.send(BridgeEvent::ResizeResult {
                                        ok,
                                        actual,
                                        supported,
                                    });
                                }
                                _ => {}
                            }
                        }
                        Err(_) => break,
                    }
                }
                connected.store(false, Ordering::SeqCst);
                if let Ok(mut g) = active_writer.lock() {
                    *g = None;
                }
                let _ = tx.send(BridgeEvent::GuestDisconnected);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}
