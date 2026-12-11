use crate::protocol::WireEvent;
use std::io::{BufWriter, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

pub struct EventClient {
    tx: Option<SyncSender<WireEvent>>,
    worker: Option<JoinHandle<()>>,
}

impl EventClient {
    pub fn connect(addr: String, spawn_hud_if_needed: bool) -> Self {
        if spawn_hud_if_needed {
            ensure_hud_running(&addr);
        }

        let (tx, rx) = mpsc::sync_channel::<WireEvent>(2048);
        let worker = thread::spawn(move || {
            let mut stream: Option<BufWriter<TcpStream>> = None;
            let mut last_attempt = Instant::now() - Duration::from_secs(10);

            while let Ok(ev) = rx.recv() {
                let Ok(mut line) = serde_json::to_string(&ev) else {
                    continue;
                };
                line.push('\n');

                if stream.is_none() && last_attempt.elapsed() >= Duration::from_millis(500) {
                    last_attempt = Instant::now();
                    if let Some(s) = try_connect(&addr) {
                        stream = Some(BufWriter::new(s));
                    }
                }

                if let Some(w) = stream.as_mut() {
                    if w.write_all(line.as_bytes()).is_err() || w.flush().is_err() {
                        stream = None;
                    }
                }
            }
        });

        Self {
            tx: Some(tx),
            worker: Some(worker),
        }
    }

    pub fn send(&self, ev: WireEvent) {
        if let Some(tx) = &self.tx {
            match tx.try_send(ev) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
            }
        }
    }
}

impl Drop for EventClient {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

fn try_connect(addr: &str) -> Option<TcpStream> {
    let sock_addr: SocketAddr = addr.parse().ok()?;
    let stream = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(180)).ok()?;
    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
    let _ = stream.set_nodelay(true);
    Some(stream)
}

pub fn send_control_once(addr: &str, action: &str) -> bool {
    let Some(mut stream) = try_connect(addr) else {
        return false;
    };
    let ev = WireEvent::Control {
        action: action.to_string(),
    };
    if let Ok(mut line) = serde_json::to_string(&ev) {
        line.push('\n');
        let _ = stream.write_all(line.as_bytes());
        let _ = stream.flush();
        return true;
    }
    false
}

pub fn ensure_hud_running(addr: &str) {
    if try_connect(addr).is_some() {
        return;
    }
    let Ok(sock_addr) = addr.parse::<SocketAddr>() else {
        return;
    };
    if !sock_addr.ip().is_loopback() {
        return;
    }

    let Ok(exe) = std::env::current_exe() else {
        return;
    };

    let spawn_res = Command::new(exe)
        .args(["hud", "--addr", addr])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn();

    if spawn_res.is_ok() {
        for _ in 0..12 {
            if try_connect(addr).is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
    }
}
