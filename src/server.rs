use crate::protocol::WireEvent;
use crate::store::AppState;
use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub fn spawn_server(
    addr: String,
    state: Arc<Mutex<AppState>>,
    hwnd_raw: usize,
    notify_msg: u32,
    notify_queued: Arc<AtomicBool>,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(&addr)?;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let st = Arc::clone(&state);
            let q = Arc::clone(&notify_queued);
            thread::spawn(move || handle_client(stream, st, hwnd_raw, notify_msg, q));
        }
    });
    Ok(())
}

fn handle_client(
    stream: TcpStream,
    state: Arc<Mutex<AppState>>,
    hwnd_raw: usize,
    notify_msg: u32,
    notify_queued: Arc<AtomicBool>,
) {
    let reader = BufReader::new(stream);
    let mut seen_ids: Vec<String> = Vec::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(ev) = serde_json::from_str::<WireEvent>(trimmed) else {
            continue;
        };
        if let Some(sid) = event_session_id(&ev) {
            if !seen_ids.iter().any(|x| x == sid) {
                seen_ids.push(sid.to_string());
            }
        }
        if let Ok(mut guard) = state.lock() {
            guard.apply_event(&ev, false);
        }
        post_notify(hwnd_raw, notify_msg, &notify_queued);
    }

    if !seen_ids.is_empty() {
        let changed = state
            .lock()
            .map(|mut g| g.mark_disconnected(&seen_ids))
            .unwrap_or(false);
        if changed {
            post_notify(hwnd_raw, notify_msg, &notify_queued);
        }
    }
}

fn post_notify(hwnd_raw: usize, notify_msg: u32, notify_queued: &AtomicBool) {
    if !notify_queued.swap(true, Ordering::AcqRel) {
        unsafe {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let _ = PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0));
        }
    }
}

fn event_session_id(ev: &WireEvent) -> Option<&str> {
    match ev {
        WireEvent::Start { id, .. }
        | WireEvent::Metric { id, .. }
        | WireEvent::Progress { id, .. }
        | WireEvent::Alert { id, .. }
        | WireEvent::Finish { id, .. } => Some(id.as_str()),
        WireEvent::Control { .. } => None,
    }
}
