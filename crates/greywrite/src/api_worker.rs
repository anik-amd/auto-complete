//! Background completion worker. Requests carry a generation id; stale
//! results (after the caret moved or overlay was dismissed) are dropped.

use greywrite_core::{ChatMessage, Config, OpenAiClient};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::win;

pub struct ApiRequest {
    pub id: u64,
    pub messages: Vec<ChatMessage>,
    pub max_tokens: u32,
    pub temperature: f32,
    pub config: Config,
    pub hwnd: isize,
    pub msg: u32,
}

pub struct ApiWorker {
    tx: Sender<ApiRequest>,
    latest: Arc<AtomicU64>,
}

impl ApiWorker {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<ApiRequest>();
        let latest = Arc::new(AtomicU64::new(0));
        let latest_clone = Arc::clone(&latest);
        let _ = thread::Builder::new()
            .name("greywrite-api".to_string())
            .spawn(move || worker_main(rx, latest_clone));
        Self { tx, latest }
    }

    /// Mark `generation` as the only result the UI still cares about.
    pub fn set_generation(&self, generation: u64) {
        self.latest.store(generation, Ordering::SeqCst);
    }

    pub fn submit(&self, req: ApiRequest) {
        self.latest.store(req.id, Ordering::SeqCst);
        let _ = self.tx.send(req);
    }
}

fn worker_main(rx: mpsc::Receiver<ApiRequest>, latest: Arc<AtomicU64>) {
    loop {
        let Ok(mut req) = rx.recv() else { break };
        // Coalesce queued requests: only the newest one matters.
        while let Ok(next) = rx.try_recv() {
            req = next;
        }
        if req.id != latest.load(Ordering::SeqCst) {
            continue;
        }
        let client = OpenAiClient::from_config(&req.config);
        let result = client
            .complete(&req.messages, req.max_tokens, req.temperature)
            .map_err(|e| e.to_string());
        if req.id != latest.load(Ordering::SeqCst) {
            continue;
        }
        let ptr = Box::into_raw(Box::new(result));
        let hwnd = win::hwnd_from_isize(req.hwnd);
        if unsafe {
            PostMessageW(
                Some(hwnd),
                req.msg,
                WPARAM(req.id as usize),
                LPARAM(ptr as isize),
            )
        }
        .is_err()
        {
            unsafe {
                drop(Box::from_raw(ptr));
            }
        }
    }
}
