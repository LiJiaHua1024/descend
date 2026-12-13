use crate::protocol::WireEvent;
use std::collections::VecDeque;
use std::io::{BufWriter, ErrorKind, Write};
use std::net::{SocketAddr, TcpStream};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;
const MAX_HISTORY_EVENTS: usize = 10_000;
const RECONNECT_INTERVAL: Duration = Duration::from_millis(400);

#[derive(Default)]
struct ReplayBuffer {
    start_line: Option<String>,
    history: VecDeque<String>,
    latest_progress: Option<String>,
    finish_line: Option<String>,
}

impl ReplayBuffer {
    fn is_empty(&self) -> bool {
        self.start_line.is_none()
            && self.history.is_empty()
            && self.latest_progress.is_none()
            && self.finish_line.is_none()
    }

    fn record(&mut self, ev: &WireEvent, line: String) {
        match ev {
            WireEvent::Start { .. } => {
                self.start_line = Some(line);
            }
            WireEvent::Metric { .. } | WireEvent::Alert { .. } => {
                if self.history.len() >= MAX_HISTORY_EVENTS {
                    self.history.pop_front();
                }
                self.history.push_back(line);
            }
            WireEvent::Progress { .. } => {
                self.latest_progress = Some(line);
            }
            WireEvent::Finish { .. } => {
                self.finish_line = Some(line);
            }
            WireEvent::Control { .. } => {}
        }
    }

    fn write_all(&self, w: &mut BufWriter<TcpStream>) -> std::io::Result<()> {
        if let Some(s) = &self.start_line {
            w.write_all(s.as_bytes())?;
        }
        for line in &self.history {
            w.write_all(line.as_bytes())?;
        }
        if let Some(p) = &self.latest_progress {
            w.write_all(p.as_bytes())?;
        }
        if let Some(f) = &self.finish_line {
            w.write_all(f.as_bytes())?;
        }
        w.flush()
    }
}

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
            let mut replay = ReplayBuffer::default();
            let mut last_attempt = Instant::now() - Duration::from_secs(10);

            loop {
                match rx.recv_timeout(RECONNECT_INTERVAL) {
                    Ok(ev) => {
                        let Ok(mut line) = serde_json::to_string(&ev) else {
                            continue;
                        };
                        line.push('\n');

                        let is_control = matches!(ev, WireEvent::Control { .. });
                        let is_priority =
                            matches!(ev, WireEvent::Start { .. } | WireEvent::Finish { .. });
                        if !is_control {
                            replay.record(&ev, line.clone());
                        }

                        if stream.is_some()
                            && !stream
                                .as_ref()
                                .is_some_and(|w| is_stream_alive(w.get_ref()))
                        {
                            stream = None;
                        }

                        if stream.is_none() {
                            if is_priority || last_attempt.elapsed() >= RECONNECT_INTERVAL {
                                last_attempt = Instant::now();
                                if let Some(mut w) = connect_and_replay(&addr, &replay) {
                                    if is_control {
                                        if w.write_all(line.as_bytes()).is_ok() && w.flush().is_ok()
                                        {
                                            stream = Some(w);
                                        }
                                    } else {
                                        stream = Some(w);
                                    }
                                }
                            }
                        } else if let Some(w) = stream.as_mut() {
                            if w.write_all(line.as_bytes()).is_err() || w.flush().is_err() {
                                stream = None;
                                if !is_control && last_attempt.elapsed() >= RECONNECT_INTERVAL {
                                    last_attempt = Instant::now();
                                    if let Some(w2) = connect_and_replay(&addr, &replay) {
                                        stream = Some(w2);
                                    }
                                }
                            }
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if stream.is_some()
                            && !stream
                                .as_ref()
                                .is_some_and(|w| is_stream_alive(w.get_ref()))
                        {
                            stream = None;
                        }
                        if stream.is_none()
                            && !replay.is_empty()
                            && last_attempt.elapsed() >= RECONNECT_INTERVAL
                        {
                            last_attempt = Instant::now();
                            if let Some(w) = connect_and_replay(&addr, &replay) {
                                stream = Some(w);
                            }
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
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

fn connect_and_replay(addr: &str, replay: &ReplayBuffer) -> Option<BufWriter<TcpStream>> {
    let stream = try_connect(addr)?;
    let mut w = BufWriter::new(stream);
    if !replay.is_empty() && replay.write_all(&mut w).is_err() {
        return None;
    }
    Some(w)
}

fn is_stream_alive(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let alive = match stream.peek(&mut [0u8; 1]) {
        Ok(0) => false,
        Ok(_) => true,
        Err(e) if e.kind() == ErrorKind::WouldBlock => true,
        Err(_) => false,
    };
    let _ = stream.set_nonblocking(false);
    alive
}

fn try_connect(addr: &str) -> Option<TcpStream> {
    let sock_addr: SocketAddr = addr.parse().ok()?;
    let stream = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(180)).ok()?;
    if let (Ok(local), Ok(peer)) = (stream.local_addr(), stream.peer_addr()) {
        if local == peer {
            return None;
        }
    }
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1000)));
    let _ = stream.set_nodelay(true);
    Some(stream)
}

#[cfg(windows)]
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

#[cfg(windows)]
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

    let spawned = if crate::desktop::is_interactive_default_desktop() {
        Command::new(&exe)
            .args(["hud", "--addr", addr, "--no-desktop-hop"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn()
            .is_ok()
    } else if crate::desktop::can_access_default_desktop() {
        crate::desktop::spawn_on_default_desktop(&exe, &["hud", "--addr", addr, "--no-desktop-hop"])
            .is_ok()
    } else {
        false
    };

    if spawned {
        for _ in 0..20 {
            if try_connect(addr).is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
    }
}

#[cfg(not(windows))]
pub fn ensure_hud_running(_addr: &str) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn accept_with_timeout(listener: &TcpListener, timeout: Duration) -> TcpStream {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + timeout;
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    return stream;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < deadline,
                        "timed out waiting for TCP accept after {:?}",
                        timeout
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("accept failed: {e}"),
            }
        }
    }

    #[test]
    fn event_client_buffers_and_replays_on_late_connect() {
        let addr = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().to_string()
        };

        let client = EventClient::connect(addr.clone(), false);
        client.send(WireEvent::Start {
            id: "s-late".into(),
            name: "late-run".into(),
            cwd: None,
            cmd: None,
            ts_ms: 100,
        });
        for step in 1..=3 {
            client.send(WireEvent::Metric {
                id: "s-late".into(),
                step: Some(step),
                total_steps: Some(10),
                epoch: None,
                loss: Some(3.0 - step as f64 * 0.4),
                eval_loss: None,
                lr: None,
                grad_norm: None,
                ts_ms: 100 + step * 100,
            });
            client.send(WireEvent::Progress {
                id: "s-late".into(),
                step,
                total_steps: Some(10),
                ts_ms: 100 + step * 100,
            });
        }

        thread::sleep(Duration::from_millis(120));

        // Start listener only after events were already emitted while disconnected
        let listener = TcpListener::bind(&addr).unwrap();
        let stream = accept_with_timeout(&listener, Duration::from_secs(3));
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut received = Vec::new();
        for _ in 0..5 {
            let mut line = String::new();
            let n = reader.read_line(&mut line).unwrap();
            assert!(n > 0);
            let ev: WireEvent = serde_json::from_str(line.trim()).unwrap();
            received.push(ev);
        }

        assert!(matches!(received[0], WireEvent::Start { .. }));
        assert!(matches!(
            received[1],
            WireEvent::Metric { step: Some(1), .. }
        ));
        assert!(matches!(
            received[2],
            WireEvent::Metric { step: Some(2), .. }
        ));
        assert!(matches!(
            received[3],
            WireEvent::Metric { step: Some(3), .. }
        ));
        assert!(matches!(received[4], WireEvent::Progress { step: 3, .. }));
    }

    #[test]
    fn event_client_replays_after_server_restart() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();

        let client = EventClient::connect(addr.clone(), false);
        client.send(WireEvent::Start {
            id: "s-re".into(),
            name: "reconnect-run".into(),
            cwd: None,
            cmd: None,
            ts_ms: 100,
        });
        client.send(WireEvent::Metric {
            id: "s-re".into(),
            step: Some(1),
            total_steps: Some(5),
            epoch: None,
            loss: Some(2.5),
            eval_loss: None,
            lr: None,
            grad_norm: None,
            ts_ms: 200,
        });

        let stream1 = accept_with_timeout(&listener, Duration::from_secs(3));
        stream1
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut r1 = BufReader::new(stream1);
        for _ in 0..2 {
            let mut l = String::new();
            assert!(r1.read_line(&mut l).unwrap() > 0);
        }
        drop(r1);
        drop(listener);

        // Emit Metric(2) while server is down so write triggers disconnect
        client.send(WireEvent::Metric {
            id: "s-re".into(),
            step: Some(2),
            total_steps: Some(5),
            epoch: None,
            loss: Some(1.9),
            eval_loss: None,
            lr: None,
            grad_norm: None,
            ts_ms: 300,
        });
        thread::sleep(Duration::from_millis(120));

        let mut new_listener = None;
        for _ in 0..20 {
            if let Ok(l) = TcpListener::bind(&addr) {
                new_listener = Some(l);
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let listener2 = new_listener.expect("rebind address after drop");
        let stream2 = accept_with_timeout(&listener2, Duration::from_secs(3));
        stream2
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut r2 = BufReader::new(stream2);
        let mut replayed = Vec::new();
        for _ in 0..3 {
            let mut l = String::new();
            assert!(r2.read_line(&mut l).unwrap() > 0);
            replayed.push(serde_json::from_str::<WireEvent>(l.trim()).unwrap());
        }

        assert!(matches!(replayed[0], WireEvent::Start { .. }));
        assert!(matches!(
            replayed[1],
            WireEvent::Metric { step: Some(1), .. }
        ));
        assert!(matches!(
            replayed[2],
            WireEvent::Metric { step: Some(2), .. }
        ));
    }
}
