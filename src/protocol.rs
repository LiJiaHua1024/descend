use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_ADDR: &str = "127.0.0.1:47891";

pub fn default_addr() -> String {
    std::env::var("DESCEND_ADDR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_ADDR.to_string())
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn new_session_id() -> String {
    let ts = now_ms();
    let pid = std::process::id();
    format!("{ts:x}-{pid:x}")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WireEvent {
    Start {
        id: String,
        name: String,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        cmd: Option<String>,
        ts_ms: u64,
    },
    Metric {
        id: String,
        #[serde(default)]
        step: Option<u64>,
        #[serde(default)]
        total_steps: Option<u64>,
        #[serde(default)]
        epoch: Option<f64>,
        #[serde(default)]
        loss: Option<f64>,
        #[serde(default)]
        eval_loss: Option<f64>,
        #[serde(default)]
        lr: Option<f64>,
        #[serde(default)]
        grad_norm: Option<f64>,
        ts_ms: u64,
    },
    Progress {
        id: String,
        step: u64,
        #[serde(default)]
        total_steps: Option<u64>,
        ts_ms: u64,
    },
    Alert {
        id: String,
        kind: String,
        message: String,
        ts_ms: u64,
    },
    Finish {
        id: String,
        #[serde(default)]
        exit_code: Option<i32>,
        ts_ms: u64,
    },
    Control {
        action: String,
    },
}
