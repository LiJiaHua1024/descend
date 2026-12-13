use crate::protocol::{now_ms, WireEvent};
use crate::theme::{BackdropMode, ThemeId};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

pub const DEFAULT_WIDTH: i32 = 384;
pub const DEFAULT_HEIGHT: i32 = 200;
pub const EMA_ALPHA: f64 = 0.18;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HudConfig {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: i32,
    pub height: i32,
    pub always_on_top: bool,
    pub click_through: bool,
    pub auto_popup: bool,
    pub auto_trim: bool,
    pub log_scale: bool,
    pub visible: bool,
    pub show_gpu_stats: bool,
    pub theme: ThemeId,
    pub backdrop: BackdropMode,
}

impl Default for HudConfig {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            always_on_top: true,
            click_through: false,
            auto_popup: true,
            auto_trim: true,
            log_scale: false,
            visible: true,
            show_gpu_stats: true,
            theme: ThemeId::Obsidian,
            backdrop: BackdropMode::Solid,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionStatus {
    Running,
    Completed(Option<i32>),
    Stopped,
    Alerted,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverfitWarning {
    pub best_val: f64,
    pub latest_val: f64,
    pub rise_pct: f64,
    pub consecutive_worse: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LossPoint {
    pub step: f64,
    pub loss: f64,
    pub ema: f64,
    pub lr: Option<f64>,
    pub grad_norm: Option<f64>,
    pub epoch: Option<f64>,
    pub ts_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalPoint {
    pub step: f64,
    pub eval_loss: f64,
    pub ts_ms: u64,
}

#[derive(Debug, Clone)]
pub struct SessionState {
    pub id: String,
    pub name: String,
    pub cwd: Option<String>,
    pub cmd: Option<String>,
    pub status: SessionStatus,
    pub started_at_ms: u64,
    pub updated_at_ms: u64,
    pub last_progress_ms: u64,
    pub ended_at_ms: Option<u64>,
    pub points: Vec<LossPoint>,
    pub eval_points: Vec<EvalPoint>,
    pub current_step: u64,
    pub total_steps: Option<u64>,
    pub latest_lr: Option<f64>,
    pub latest_grad_norm: Option<f64>,
    pub latest_epoch: Option<f64>,
    pub alert_message: Option<String>,
    pub log_path: Option<PathBuf>,
}

impl SessionState {
    pub fn new(id: String, name: String, started_at_ms: u64) -> Self {
        Self {
            id,
            name,
            cwd: None,
            cmd: None,
            status: SessionStatus::Running,
            started_at_ms,
            updated_at_ms: started_at_ms,
            last_progress_ms: started_at_ms,
            ended_at_ms: None,
            points: Vec::new(),
            eval_points: Vec::new(),
            current_step: 0,
            total_steps: None,
            latest_lr: None,
            latest_grad_norm: None,
            latest_epoch: None,
            alert_message: None,
            log_path: None,
        }
    }

    pub fn estimate_eta_secs(&self, now_ms: u64) -> Option<u64> {
        if self.status != SessionStatus::Running {
            return None;
        }
        let tot = self.total_steps?;
        if tot <= self.current_step || self.current_step < 2 {
            return None;
        }
        let active_ms = self.last_progress_ms.saturating_sub(self.started_at_ms);
        if active_ms < 500 {
            return None;
        }
        let ms_per_step = active_ms as f64 / self.current_step as f64;
        let raw_rem_ms = ms_per_step * (tot - self.current_step) as f64;
        let since_last_ms = now_ms.saturating_sub(self.last_progress_ms) as f64;
        let rem_ms = (raw_rem_ms - since_last_ms).max(0.0);
        Some((rem_ms / 1000.0).round() as u64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundAlertKind {
    None,
    Overfit,
    Alerted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitcherInfo {
    pub index: Option<usize>,
    pub total: usize,
    pub multiple_running: bool,
    pub bg_alert: BackgroundAlertKind,
}

#[derive(Debug, Clone)]
pub struct RenderSnapshot {
    pub session: Option<SessionState>,
    pub compare_session: Option<SessionState>,
    pub config: HudConfig,
    pub hover_pos: Option<(f32, f32)>,
    pub is_window_hovered: bool,
    pub copied_feedback: bool,
    pub gpu_stats: Option<crate::gpu::GpuStats>,
    pub switcher: Option<SwitcherInfo>,
    pub now_ms: u64,
}

pub struct AppState {
    pub config: HudConfig,
    pub sessions: Vec<SessionState>,
    pub active_id: Option<String>,
    pub compare_id: Option<String>,
    pub pending_auto_show: bool,
    pub pending_control_action: Option<String>,
    persist_enabled: bool,
}

impl AppState {
    pub fn load() -> Self {
        let config = load_config();
        let sessions = load_recent_sessions(10);
        let active_id = sessions.last().map(|s| s.id.clone());
        Self {
            config,
            sessions,
            active_id,
            compare_id: None,
            pending_auto_show: false,
            pending_control_action: None,
            persist_enabled: true,
        }
    }

    pub fn in_memory() -> Self {
        Self {
            config: HudConfig::default(),
            sessions: Vec::new(),
            active_id: None,
            compare_id: None,
            pending_auto_show: false,
            pending_control_action: None,
            persist_enabled: false,
        }
    }

    pub fn save_config(&self) {
        if !self.persist_enabled {
            return;
        }
        save_config(&self.config);
    }

    pub fn any_running(&self) -> bool {
        self.sessions.iter().any(|s| s.status == SessionStatus::Running)
    }

    pub fn any_alerted(&self) -> bool {
        self.sessions
            .last()
            .is_some_and(|s| s.status == SessionStatus::Alerted)
            || self
                .active_session()
                .is_some_and(|s| s.status == SessionStatus::Alerted)
    }

    pub fn active_session(&self) -> Option<&SessionState> {
        let id = self.active_id.as_ref()?;
        self.sessions.iter().find(|s| &s.id == id)
    }

    pub fn compare_session(&self) -> Option<&SessionState> {
        let id = self.compare_id.as_ref()?;
        if self.active_id.as_ref() == Some(id) {
            return None;
        }
        self.sessions.iter().find(|s| &s.id == id)
    }

    pub fn snapshot(&self, hover_pos: Option<(f32, f32)>, is_window_hovered: bool) -> RenderSnapshot {
        RenderSnapshot {
            session: self.active_session().cloned(),
            compare_session: self.compare_session().cloned(),
            config: self.config.clone(),
            hover_pos,
            is_window_hovered,
            copied_feedback: false,
            gpu_stats: None,
            switcher: self.switcher_info(),
            now_ms: now_ms(),
        }
    }

    fn cycle_pool_ids(&self) -> (Vec<String>, bool) {
        let oldest_running_start = self
            .sessions
            .iter()
            .filter(|s| s.status == SessionStatus::Running)
            .map(|s| s.started_at_ms)
            .min();

        let live: Vec<String> = self
            .sessions
            .iter()
            .rev()
            .filter(|s| {
                s.status == SessionStatus::Running
                    || (s.status == SessionStatus::Alerted
                        && oldest_running_start.is_some_and(|t| s.updated_at_ms >= t))
            })
            .map(|s| s.id.clone())
            .collect();

        if live.len() >= 2 {
            return (live, true);
        }

        let recent: Vec<String> = self
            .sessions
            .iter()
            .rev()
            .take(10)
            .map(|s| s.id.clone())
            .collect();
        (recent, false)
    }

    pub fn switcher_info(&self) -> Option<SwitcherInfo> {
        let (pool, multiple_running) = self.cycle_pool_ids();
        if pool.len() < 2 {
            return None;
        }
        let index = self
            .active_id
            .as_deref()
            .and_then(|aid| pool.iter().position(|id| id == aid))
            .map(|pos| pos + 1);

        let mut bg_alert = BackgroundAlertKind::None;
        for id in &pool {
            if self.active_id.as_deref() == Some(id.as_str()) {
                continue;
            }
            let Some(s) = self.sessions.iter().find(|s| &s.id == id) else {
                continue;
            };
            if s.status == SessionStatus::Alerted {
                bg_alert = BackgroundAlertKind::Alerted;
                break;
            }
            if s.status == SessionStatus::Running && detect_overfit(s).is_some() {
                bg_alert = BackgroundAlertKind::Overfit;
            }
        }

        Some(SwitcherInfo {
            index,
            total: pool.len(),
            multiple_running,
            bg_alert,
        })
    }

    pub fn cycle_active_session(&mut self) -> bool {
        let (pool, _) = self.cycle_pool_ids();
        if pool.len() < 2 {
            return false;
        }
        let next = match self
            .active_id
            .as_deref()
            .and_then(|aid| pool.iter().position(|id| id == aid))
        {
            Some(pos) => pool[(pos + 1) % pool.len()].clone(),
            None => pool[0].clone(),
        };
        self.active_id = Some(next);
        true
    }

    pub fn apply_event(&mut self, ev: &WireEvent, from_replay: bool) {
        match ev {
            WireEvent::Control { action } => {
                if !from_replay {
                    self.pending_control_action = Some(action.clone());
                }
            }
            WireEvent::Start {
                id,
                name,
                cwd,
                cmd,
                ts_ms,
            } => {
                let existed = self.sessions.iter().any(|s| s.id == *id);
                let idx = self.ensure_session(id, Some(name), *ts_ms, !from_replay);
                let sess = &mut self.sessions[idx];
                sess.name = name.clone();
                sess.cwd = cwd.clone();
                sess.cmd = cmd.clone();
                if sess.status != SessionStatus::Alerted {
                    sess.status = SessionStatus::Running;
                    sess.ended_at_ms = None;
                }
                if existed {
                    sess.started_at_ms = sess.started_at_ms.min(*ts_ms);
                    sess.updated_at_ms = sess.updated_at_ms.max(*ts_ms);
                    sess.last_progress_ms = sess.last_progress_ms.max(*ts_ms);
                } else {
                    sess.started_at_ms = *ts_ms;
                    sess.updated_at_ms = *ts_ms;
                    sess.last_progress_ms = *ts_ms;
                }
                self.active_id = Some(id.clone());
                if !from_replay && !existed && self.config.auto_popup {
                    self.pending_auto_show = true;
                }
                if !from_replay && !existed {
                    self.append_session_event(idx, ev);
                }
            }
            WireEvent::Progress {
                id,
                step,
                total_steps,
                ts_ms,
            } => {
                let idx = self.ensure_session(id, None, *ts_ms, !from_replay);
                let sess = &mut self.sessions[idx];
                let is_dup = *step <= sess.current_step
                    && *ts_ms <= sess.updated_at_ms
                    && (total_steps.is_none() || sess.total_steps == *total_steps);
                if sess.status == SessionStatus::Stopped {
                    sess.status = SessionStatus::Running;
                    sess.ended_at_ms = None;
                }
                if *step > sess.current_step {
                    sess.last_progress_ms = *ts_ms;
                }
                sess.current_step = sess.current_step.max(*step);
                if total_steps.is_some() {
                    sess.total_steps = *total_steps;
                }
                sess.updated_at_ms = sess.updated_at_ms.max(*ts_ms);
                if !from_replay && !is_dup {
                    self.append_session_event(idx, ev);
                }
            }
            WireEvent::Metric {
                id,
                step,
                total_steps,
                epoch,
                loss,
                eval_loss,
                lr,
                grad_norm,
                ts_ms,
            } => {
                let idx = self.ensure_session(id, None, *ts_ms, !from_replay);
                let sess = &mut self.sessions[idx];
                if sess.status == SessionStatus::Stopped {
                    sess.status = SessionStatus::Running;
                    sess.ended_at_ms = None;
                }
                let is_newer_or_equal = *ts_ms >= sess.updated_at_ms;
                sess.updated_at_ms = sess.updated_at_ms.max(*ts_ms);
                if let Some(tot) = total_steps {
                    sess.total_steps = Some(*tot);
                }
                if is_newer_or_equal {
                    if lr.is_some() {
                        sess.latest_lr = *lr;
                    }
                    if grad_norm.is_some() {
                        sess.latest_grad_norm = *grad_norm;
                    }
                    if epoch.is_some() {
                        sess.latest_epoch = *epoch;
                    }
                }

                let loss_is_dup = match loss {
                    Some(l) if l.is_finite() => sess.points.iter().any(|p| {
                        p.ts_ms == *ts_ms
                            && match step {
                                Some(s) => (p.step - *s as f64).abs() < 1e-9,
                                None => (p.loss - *l).abs() <= 1e-12,
                            }
                    }),
                    _ => false,
                };

                let resolved_step = match step {
                    Some(s) => *s,
                    None => {
                        if loss_is_dup {
                            sess.current_step
                        } else if loss.is_some() {
                            sess.current_step.saturating_add(1)
                        } else {
                            sess.current_step.max(1)
                        }
                    }
                };
                if resolved_step > sess.current_step || (loss.is_some() && sess.points.is_empty()) {
                    sess.last_progress_ms = sess.last_progress_ms.max(*ts_ms);
                }
                sess.current_step = sess.current_step.max(resolved_step);

                if let Some(l) = loss {
                    if l.is_finite() && !loss_is_dup {
                        let prev_ema = sess.points.last().map(|p| p.ema);
                        let ema = ema_step(prev_ema, *l, EMA_ALPHA);
                        let step_f = resolved_step as f64;
                        sess.points.push(LossPoint {
                            step: step_f,
                            loss: *l,
                            ema,
                            lr: *lr,
                            grad_norm: *grad_norm,
                            epoch: *epoch,
                            ts_ms: *ts_ms,
                        });
                    }
                }

                let eval_is_dup = match eval_loss {
                    Some(el) if el.is_finite() => sess.eval_points.iter().any(|e| {
                        e.ts_ms == *ts_ms && (e.step - resolved_step as f64).abs() < 1e-9
                    }),
                    _ => false,
                };
                if let Some(el) = eval_loss {
                    if el.is_finite() && !eval_is_dup {
                        sess.eval_points.push(EvalPoint {
                            step: resolved_step as f64,
                            eval_loss: *el,
                            ts_ms: *ts_ms,
                        });
                    }
                }

                let has_new_loss = loss.is_some_and(|l| l.is_finite() && !loss_is_dup);
                let has_new_eval = eval_loss.is_some_and(|el| el.is_finite() && !eval_is_dup);
                let is_full_dup =
                    !has_new_loss && !has_new_eval && (loss.is_some() || eval_loss.is_some());
                if !from_replay && !is_full_dup {
                    self.append_session_event(idx, ev);
                }
            }
            WireEvent::Alert {
                id,
                kind: _,
                message,
                ts_ms,
            } => {
                let idx = self.ensure_session(id, None, *ts_ms, !from_replay);
                let sess = &mut self.sessions[idx];
                let is_dup = sess.status == SessionStatus::Alerted
                    && sess.alert_message.as_deref() == Some(message.as_str())
                    && *ts_ms <= sess.updated_at_ms;
                sess.status = SessionStatus::Alerted;
                sess.alert_message = Some(message.clone());
                sess.updated_at_ms = sess.updated_at_ms.max(*ts_ms);
                if !from_replay && !is_dup {
                    if self.config.auto_popup {
                        self.pending_auto_show = true;
                    }
                    self.append_session_event(idx, ev);
                }
            }
            WireEvent::Finish {
                id,
                exit_code,
                ts_ms,
            } => {
                let idx = self.ensure_session(id, None, *ts_ms, !from_replay);
                let sess = &mut self.sessions[idx];
                let is_dup = matches!(sess.status, SessionStatus::Completed(_))
                    && sess.ended_at_ms == Some(*ts_ms);
                if sess.status != SessionStatus::Alerted {
                    sess.status = match exit_code {
                        Some(code) => SessionStatus::Completed(Some(*code)),
                        None if !from_replay => SessionStatus::Completed(None),
                        None => SessionStatus::Stopped,
                    };
                }
                sess.ended_at_ms = Some(*ts_ms);
                sess.updated_at_ms = sess.updated_at_ms.max(*ts_ms);
                if !from_replay && !is_dup {
                    self.append_session_event(idx, ev);
                }
            }
        }
    }

    pub fn mark_disconnected(&mut self, session_ids: &[String]) -> bool {
        let mut changed = false;
        let ts = now_ms();
        for id in session_ids {
            let Some(idx) = self.sessions.iter().position(|s| &s.id == id) else {
                continue;
            };
            if self.sessions[idx].status == SessionStatus::Running {
                self.sessions[idx].status = SessionStatus::Stopped;
                self.sessions[idx].ended_at_ms = Some(ts);
                self.sessions[idx].updated_at_ms = ts;
                let finish_ev = WireEvent::Finish {
                    id: id.clone(),
                    exit_code: None,
                    ts_ms: ts,
                };
                self.append_session_event(idx, &finish_ev);
                changed = true;
            }
        }
        changed
    }

    fn ensure_session(
        &mut self,
        id: &str,
        name: Option<&str>,
        ts_ms: u64,
        create_file: bool,
    ) -> usize {
        if let Some(pos) = self.sessions.iter().position(|s| s.id == id) {
            return pos;
        }

        let display_name = name.unwrap_or("training").to_string();
        let mut sess = SessionState::new(id.to_string(), display_name.clone(), ts_ms);

        if create_file && self.persist_enabled {
            if let Some(dir) = sessions_dir() {
                let _ = fs::create_dir_all(&dir);
                let safe_name: String = display_name
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                    .take(28)
                    .collect();
                let short_id: String = id.chars().take(12).collect();
                let filename = format!("{ts_ms}_{safe_name}_{short_id}.jsonl");
                sess.log_path = Some(dir.join(filename));
                prune_old_sessions(&dir, 30);
            }
        }

        self.sessions.push(sess);
        if self.sessions.len() > 20 {
            self.sessions.remove(0);
        }
        if self.active_id.is_none() {
            self.active_id = Some(id.to_string());
        }
        self.sessions.len() - 1
    }

    fn append_session_event(&self, idx: usize, ev: &WireEvent) {
        if !self.persist_enabled {
            return;
        }
        let Some(path) = self.sessions.get(idx).and_then(|s| s.log_path.as_ref()) else {
            return;
        };
        if let Ok(line) = serde_json::to_string(ev) {
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(file, "{line}");
            }
        }
    }
}

pub fn data_root() -> Option<PathBuf> {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return Some(PathBuf::from(local).join("descend"));
        }
    }
    std::env::var("USERPROFILE")
        .ok()
        .map(|p| PathBuf::from(p).join(".descend"))
}

pub fn sessions_dir() -> Option<PathBuf> {
    data_root().map(|r| r.join("sessions"))
}

fn config_path() -> Option<PathBuf> {
    data_root().map(|r| r.join("config.json"))
}

fn load_config() -> HudConfig {
    let Some(path) = config_path() else {
        return HudConfig::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return HudConfig::default();
    };
    let mut cfg: HudConfig = serde_json::from_str(&raw).unwrap_or_default();
    cfg.width = cfg.width.clamp(280, 1200);
    cfg.height = cfg.height.clamp(150, 800);
    cfg
}

fn save_config(cfg: &HudConfig) {
    let Some(path) = config_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(path, json);
    }
}

fn prune_old_sessions(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
                Some((e.file_name().to_string_lossy().into_owned(), p))
            } else {
                None
            }
        })
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let remove_count = files.len().saturating_sub(keep);
    for (_, path) in files.into_iter().take(remove_count) {
        let _ = fs::remove_file(path);
    }
}

fn load_recent_sessions(limit: usize) -> Vec<SessionState> {
    let Some(dir) = sessions_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
                Some((e.file_name().to_string_lossy().into_owned(), p))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.len() > limit {
        files = files.split_off(files.len() - limit);
    }

    let mut tmp = AppState::in_memory();
    for (_, path) in files {
        let Ok(file) = fs::File::open(&path) else {
            continue;
        };
        let reader = BufReader::new(file);
        let mut session_id: Option<String> = None;
        for line in reader.lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(ev) = serde_json::from_str::<WireEvent>(&line) {
                if session_id.is_none() {
                    session_id = event_session_id(&ev).map(str::to_string);
                }
                tmp.apply_event(&ev, true);
            }
        }
        if let Some(sid) = session_id {
            if let Some(s) = tmp.sessions.iter_mut().find(|s| s.id == sid) {
                if s.status == SessionStatus::Running {
                    // Stale session from a prior run whose Finish was missed
                    s.status = SessionStatus::Stopped;
                }
                s.log_path = Some(path);
            }
        }
    }
    tmp.sessions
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

pub fn ema_step(prev_ema: Option<f64>, raw: f64, alpha: f64) -> f64 {
    match prev_ema {
        Some(prev) => alpha * raw + (1.0 - alpha) * prev,
        None => raw,
    }
}

pub fn map_y_val(v: f64, log_scale: bool) -> f64 {
    if log_scale {
        v.max(1e-5).ln()
    } else {
        v
    }
}

pub fn unmap_y_val(mapped: f64, log_scale: bool) -> f64 {
    if log_scale {
        mapped.exp()
    } else {
        mapped
    }
}

pub fn compute_y_bounds(
    points: &[LossPoint],
    evals: &[EvalPoint],
    compare: Option<&[LossPoint]>,
    auto_trim: bool,
    log_scale: bool,
) -> (f64, f64) {
    if points.is_empty() && evals.is_empty() {
        return (0.0, 1.0);
    }

    let full = scan_range(points, evals, compare, 0, log_scale);
    let mut range = full;

    if auto_trim && points.len() >= 12 {
        let skip = ((points.len() as f64 * 0.08).round() as usize).clamp(1, 10);
        if skip < points.len() {
            let trimmed = scan_range(points, evals, compare, skip, log_scale);
            let full_span = (full.1 - full.0).max(1e-9);
            let trimmed_span = (trimmed.1 - trimmed.0).max(1e-9);
            // Trim only when initial warmup spike dominates >45% of vertical space.
            if trimmed_span < full_span * 0.55 {
                range = trimmed;
            }
        }
    }

    let (mut lo, mut hi) = range;
    if !lo.is_finite() || !hi.is_finite() {
        return (0.0, 1.0);
    }
    let span = hi - lo;
    if span.abs() < 1e-6 {
        let pad = (hi.abs() * 0.1).max(0.05);
        lo -= pad;
        hi += pad;
    } else {
        lo -= span * 0.10;
        hi += span * 0.10;
    }
    if !log_scale && lo < 0.0 && points.iter().all(|p| p.loss >= 0.0) {
        lo = 0.0;
    }
    (lo, hi)
}

fn scan_range(
    points: &[LossPoint],
    evals: &[EvalPoint],
    compare: Option<&[LossPoint]>,
    skip: usize,
    log_scale: bool,
) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let slice = if skip < points.len() { &points[skip..] } else { points };
    let min_step = slice.first().map(|p| p.step).unwrap_or(0.0);

    for p in slice {
        for v in [p.loss, p.ema] {
            let m = map_y_val(v, log_scale);
            lo = lo.min(m);
            hi = hi.max(m);
        }
    }
    for e in evals {
        if e.step >= min_step {
            let m = map_y_val(e.eval_loss, log_scale);
            lo = lo.min(m);
            hi = hi.max(m);
        }
    }
    if let Some(cmp) = compare {
        for p in cmp {
            if p.step >= min_step {
                let m = map_y_val(p.ema, log_scale);
                lo = lo.min(m);
                hi = hi.max(m);
            }
        }
    }
    (lo, hi)
}

pub fn nice_ticks(lo: f64, hi: f64, log_scale: bool, target_count: usize) -> Vec<f64> {
    if !lo.is_finite() || !hi.is_finite() || hi <= lo || target_count < 2 {
        return vec![];
    }

    if log_scale {
        let step = (hi - lo) / (target_count as f64 + 1.0);
        return (1..=target_count).map(|i| lo + step * i as f64).collect();
    }

    let raw_step = (hi - lo) / (target_count as f64 + 0.5);
    let pow10 = 10f64.powf(raw_step.log10().floor());
    let frac = raw_step / pow10;
    let nice_frac = if frac <= 1.5 {
        1.0
    } else if frac <= 3.0 {
        2.0
    } else if frac <= 7.0 {
        5.0
    } else {
        10.0
    };
    let step = nice_frac * pow10;
    let start = (lo / step).ceil() * step;
    let mut ticks = Vec::new();
    let mut v = start;
    let margin = (hi - lo) * 0.04;
    while v <= hi - margin && ticks.len() < 6 {
        if v >= lo + margin {
            ticks.push(v);
        }
        v += step;
    }
    if ticks.is_empty() {
        ticks.push((lo + hi) * 0.5);
    }
    ticks
}

pub fn downsample_indices(len: usize, max_points: usize) -> Vec<usize> {
    if len <= max_points || max_points < 4 {
        return (0..len).collect();
    }
    let mut idxs = Vec::with_capacity(max_points);
    idxs.push(0);
    let inner = max_points - 2;
    let span = (len - 2) as f64 / inner as f64;
    for i in 0..inner {
        let pos = 1 + ((i as f64 + 0.5) * span).floor() as usize;
        let clamped = pos.min(len - 2);
        if *idxs.last().unwrap() != clamped {
            idxs.push(clamped);
        }
    }
    if *idxs.last().unwrap() != len - 1 {
        idxs.push(len - 1);
    }
    idxs
}

/// Fritsch-Carlson monotone cubic Hermite spline converted to cubic Bezier segments.
/// Returns `(c1, c2, end_pt)` for each segment from `pts[i]` to `pts[i+1]`.
pub fn monotone_cubic_beziers(pts: &[(f32, f32)]) -> Vec<((f32, f32), (f32, f32), (f32, f32))> {
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    if n == 2 {
        let p0 = pts[0];
        let p1 = pts[1];
        let dx = (p1.0 - p0.0) / 3.0;
        let dy = (p1.1 - p0.1) / 3.0;
        return vec![((p0.0 + dx, p0.1 + dy), (p1.0 - dx, p1.1 - dy), p1)];
    }

    let mut dx = Vec::with_capacity(n - 1);
    let mut dy = Vec::with_capacity(n - 1);
    let mut slopes = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let d_x = (pts[i + 1].0 - pts[i].0).max(1e-4);
        let d_y = pts[i + 1].1 - pts[i].1;
        dx.push(d_x);
        dy.push(d_y);
        slopes.push(d_y / d_x);
    }

    let mut tangents = vec![0.0f32; n];
    tangents[0] = slopes[0];
    tangents[n - 1] = slopes[n - 2];
    for i in 1..(n - 1) {
        if slopes[i - 1] * slopes[i] <= 0.0 {
            tangents[i] = 0.0;
        } else {
            // Harmonic mean weighted by segment lengths
            let w1 = 2.0 * dx[i] + dx[i - 1];
            let w2 = dx[i] + 2.0 * dx[i - 1];
            tangents[i] = (w1 + w2) / (w1 / slopes[i - 1] + w2 / slopes[i]);
        }
    }

    // Fritsch-Carlson monotonicity clamp
    for i in 0..(n - 1) {
        let s = slopes[i];
        if s.abs() < 1e-7 {
            tangents[i] = 0.0;
            tangents[i + 1] = 0.0;
        } else {
            let a = tangents[i] / s;
            let b = tangents[i + 1] / s;
            let r2 = a * a + b * b;
            if r2 > 9.0 {
                let t = 3.0 / r2.sqrt();
                tangents[i] = t * a * s;
                tangents[i + 1] = t * b * s;
            }
        }
    }

    let mut segs = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let p0 = pts[i];
        let p1 = pts[i + 1];
        let h = dx[i] / 3.0;
        let c1 = (p0.0 + h, p0.1 + tangents[i] * h);
        let c2 = (p1.0 - h, p1.1 - tangents[i + 1] * h);
        segs.push((c1, c2, p1));
    }
    segs
}

pub fn detect_overfit(sess: &SessionState) -> Option<OverfitWarning> {
    let evals = &sess.eval_points;
    if evals.len() < 3 {
        return None;
    }

    let (best_idx, best_pt) = evals
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.eval_loss.total_cmp(&b.eval_loss))?;

    // Require at least 2 subsequent evaluations after the best checkpoint.
    if best_idx + 2 > evals.len() - 1 {
        return None;
    }

    let prev = &evals[evals.len() - 2];
    let last = &evals[evals.len() - 1];
    let best_val = best_pt.eval_loss;

    if prev.eval_loss <= best_val || last.eval_loss <= best_val {
        return None;
    }
    if last.eval_loss < prev.eval_loss * 0.995 {
        return None;
    }

    let abs_rise = last.eval_loss - best_val;
    let rel_rise = abs_rise / best_val.max(1e-6);
    if rel_rise < 0.03 || abs_rise < 0.02 {
        return None;
    }

    // Scissors check: training EMA must still be descending relative to the best eval step.
    if sess.points.len() >= 2 {
        let best_step = best_pt.step;
        let ema_at_best = sess
            .points
            .iter()
            .min_by(|a, b| (a.step - best_step).abs().total_cmp(&(b.step - best_step).abs()))?
            .ema;
        let latest_ema = sess.points.last()?.ema;
        if latest_ema >= ema_at_best * 0.985 {
            return None;
        }
    }

    let consecutive_worse = evals[best_idx + 1..]
        .iter()
        .rev()
        .take_while(|e| e.eval_loss > best_val)
        .count();

    Some(OverfitWarning {
        best_val,
        latest_val: last.eval_loss,
        rise_pct: rel_rise * 100.0,
        consecutive_worse,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_trim_hides_warmup_spike() {
        let mut pts = Vec::new();
        for i in 0..30 {
            let loss = if i == 0 {
                11.5
            } else if i == 1 {
                6.2
            } else {
                1.9 - (i as f64) * 0.02
            };
            pts.push(LossPoint {
                step: i as f64,
                loss,
                ema: loss,
                lr: None,
                grad_norm: None,
                epoch: None,
                ts_ms: i as u64,
            });
        }
        let full = compute_y_bounds(&pts, &[], None, false, false);
        let trimmed = compute_y_bounds(&pts, &[], None, true, false);
        assert!(full.1 > 10.0);
        assert!(trimmed.1 < 3.0);
    }

    #[test]
    fn monotone_cubic_does_not_overshoot_monotone_data() {
        let pts = vec![(0.0, 100.0), (20.0, 90.0), (40.0, 40.0), (60.0, 40.0), (80.0, 38.0)];
        let segs = monotone_cubic_beziers(&pts);
        assert_eq!(segs.len(), 4);
        for (i, (c1, c2, end)) in segs.iter().enumerate() {
            let y0 = pts[i].1;
            let y1 = end.1;
            let lo = y0.min(y1) - 0.01;
            let hi = y0.max(y1) + 0.01;
            assert!(c1.1 >= lo && c1.1 <= hi, "c1 overshoot at seg {i}: {}", c1.1);
            assert!(c2.1 >= lo && c2.1 <= hi, "c2 overshoot at seg {i}: {}", c2.1);
        }
    }

    #[test]
    fn jsonl_roundtrip_and_state_apply() {
        let mut st = AppState::in_memory();
        st.apply_event(
            &WireEvent::Start {
                id: "s1".into(),
                name: "stave-v5".into(),
                cwd: None,
                cmd: None,
                ts_ms: 100,
            },
            false,
        );
        st.apply_event(
            &WireEvent::Metric {
                id: "s1".into(),
                step: Some(1),
                total_steps: Some(10),
                epoch: Some(0.1),
                loss: Some(2.4),
                eval_loss: None,
                lr: Some(1e-4),
                grad_norm: Some(1.2),
                ts_ms: 200,
            },
            false,
        );
        st.apply_event(
            &WireEvent::Metric {
                id: "s1".into(),
                step: Some(2),
                total_steps: Some(10),
                epoch: Some(0.2),
                loss: Some(2.0),
                eval_loss: Some(2.1),
                lr: Some(1e-4),
                grad_norm: Some(0.9),
                ts_ms: 300,
            },
            false,
        );
        let sess = st.active_session().unwrap();
        assert_eq!(sess.points.len(), 2);
        assert_eq!(sess.eval_points.len(), 1);
        assert!(sess.points[1].ema < 2.4 && sess.points[1].ema > 2.0);
    }

    fn make_eval_test_session(train_vals: &[(f64, f64)], eval_vals: &[(f64, f64)]) -> SessionState {
        let mut s = SessionState::new("t".into(), "test".into(), 1000);
        for &(step, ema) in train_vals {
            s.points.push(LossPoint {
                step,
                loss: ema,
                ema,
                lr: None,
                grad_norm: None,
                epoch: None,
                ts_ms: 1000 + step as u64 * 100,
            });
        }
        for &(step, eval_loss) in eval_vals {
            s.eval_points.push(EvalPoint {
                step,
                eval_loss,
                ts_ms: 1000 + step as u64 * 100,
            });
        }
        s
    }

    #[test]
    fn overfit_not_triggered_on_healthy_descent() {
        let s = make_eval_test_session(
            &[(10.0, 2.0), (20.0, 1.6), (30.0, 1.3), (40.0, 1.1)],
            &[(10.0, 2.1), (20.0, 1.7), (30.0, 1.45), (40.0, 1.25)],
        );
        assert!(detect_overfit(&s).is_none());
    }

    #[test]
    fn overfit_not_triggered_on_single_val_bump() {
        let s = make_eval_test_session(
            &[(10.0, 2.0), (20.0, 1.5), (30.0, 1.2)],
            &[(10.0, 2.1), (20.0, 1.6), (30.0, 1.8)],
        );
        assert!(detect_overfit(&s).is_none());
    }

    #[test]
    fn overfit_not_triggered_when_train_also_rises() {
        let s = make_eval_test_session(
            &[(10.0, 2.0), (20.0, 1.4), (30.0, 1.6), (40.0, 1.9)],
            &[(10.0, 2.1), (20.0, 1.5), (30.0, 1.7), (40.0, 2.0)],
        );
        assert!(detect_overfit(&s).is_none());
    }

    #[test]
    fn overfit_triggered_on_scissors_and_clears_on_recovery() {
        let mut s = make_eval_test_session(
            &[(10.0, 2.0), (20.0, 1.5), (30.0, 1.2), (40.0, 1.0)],
            &[(10.0, 2.1), (20.0, 1.55), (30.0, 1.62), (40.0, 1.75)],
        );
        let warn = detect_overfit(&s).expect("expected overfit warning");
        assert_eq!(warn.consecutive_worse, 2);
        assert!(warn.rise_pct > 10.0);

        // New best eval checkpoint clears warning automatically
        s.points.push(LossPoint {
            step: 50.0,
            loss: 0.9,
            ema: 0.92,
            lr: None,
            grad_norm: None,
            epoch: None,
            ts_ms: 6000,
        });
        s.eval_points.push(EvalPoint {
            step: 50.0,
            eval_loss: 1.48,
            ts_ms: 6000,
        });
        assert!(detect_overfit(&s).is_none());
    }

    #[test]
    fn eta_counts_down_smoothly_and_never_runs_away() {
        let mut s = SessionState::new("e".into(), "eta".into(), 1_000);
        s.total_steps = Some(80);
        s.current_step = 10;
        s.last_progress_ms = 11_000; // 1.0s per step -> 70s remaining at t=11_000

        assert_eq!(s.estimate_eta_secs(11_000), Some(70));
        assert_eq!(s.estimate_eta_secs(14_000), Some(67));
        assert_eq!(s.estimate_eta_secs(100_000), Some(0));

        s.status = SessionStatus::Stopped;
        assert_eq!(s.estimate_eta_secs(14_000), None);
    }

    #[test]
    fn disconnect_marks_running_session_stopped() {
        let mut st = AppState::in_memory();
        st.apply_event(
            &WireEvent::Start {
                id: "s1".into(),
                name: "demo".into(),
                cwd: None,
                cmd: None,
                ts_ms: 1000,
            },
            false,
        );
        st.apply_event(
            &WireEvent::Progress {
                id: "s1".into(),
                step: 11,
                total_steps: Some(80),
                ts_ms: 2000,
            },
            false,
        );
        assert!(st.any_running());
        assert!(st.mark_disconnected(&["s1".into()]));
        assert!(!st.any_running());
        assert_eq!(st.active_session().unwrap().status, SessionStatus::Stopped);
        assert!(st.active_session().unwrap().ended_at_ms.is_some());
    }

    #[test]
    fn apply_event_is_idempotent_on_reconnect_replay() {
        let mut st = AppState::in_memory();
        let events = vec![
            WireEvent::Start {
                id: "s-idem".into(),
                name: "idem".into(),
                cwd: None,
                cmd: None,
                ts_ms: 1000,
            },
            WireEvent::Metric {
                id: "s-idem".into(),
                step: Some(1),
                total_steps: Some(10),
                epoch: Some(0.1),
                loss: Some(2.6),
                eval_loss: None,
                lr: Some(1e-4),
                grad_norm: Some(1.0),
                ts_ms: 2000,
            },
            WireEvent::Metric {
                id: "s-idem".into(),
                step: Some(2),
                total_steps: Some(10),
                epoch: Some(0.2),
                loss: Some(2.1),
                eval_loss: Some(2.3),
                lr: Some(8e-5),
                grad_norm: Some(0.8),
                ts_ms: 3000,
            },
            WireEvent::Progress {
                id: "s-idem".into(),
                step: 2,
                total_steps: Some(10),
                ts_ms: 3000,
            },
        ];

        for ev in &events {
            st.apply_event(ev, false);
        }
        st.mark_disconnected(&["s-idem".into()]);
        for ev in &events {
            st.apply_event(ev, false);
        }
        st.apply_event(
            &WireEvent::Metric {
                id: "s-idem".into(),
                step: Some(3),
                total_steps: Some(10),
                epoch: Some(0.3),
                loss: Some(1.7),
                eval_loss: None,
                lr: Some(6e-5),
                grad_norm: Some(0.7),
                ts_ms: 4000,
            },
            false,
        );

        let sess = st.active_session().unwrap();
        assert_eq!(sess.status, SessionStatus::Running);
        assert_eq!(sess.started_at_ms, 1000);
        assert_eq!(sess.points.len(), 3);
        assert_eq!(sess.eval_points.len(), 1);
        assert_eq!(sess.current_step, 3);
    }

    #[test]
    fn switcher_cycles_running_sessions_and_detects_background_alerts() {
        let mut st = AppState::in_memory();
        st.apply_event(
            &WireEvent::Start {
                id: "s1".into(),
                name: "run-a".into(),
                cwd: None,
                cmd: None,
                ts_ms: 1000,
            },
            false,
        );
        st.apply_event(
            &WireEvent::Start {
                id: "s2".into(),
                name: "run-b".into(),
                cwd: None,
                cmd: None,
                ts_ms: 2000,
            },
            false,
        );

        let info = st.switcher_info().expect("two running sessions");
        assert!(info.multiple_running);
        assert_eq!(info.total, 2);
        assert_eq!(info.index, Some(1));
        assert_eq!(info.bg_alert, BackgroundAlertKind::None);

        assert!(st.cycle_active_session());
        assert_eq!(st.active_id.as_deref(), Some("s1"));
        assert!(st.cycle_active_session());
        assert_eq!(st.active_id.as_deref(), Some("s2"));

        // Overfit on background running session s1 while viewing s2
        for (i, &(loss, eval_opt)) in [
            (2.0, Some(2.1)),
            (1.5, Some(1.55)),
            (1.2, Some(1.62)),
            (1.0, Some(1.75)),
        ]
        .iter()
        .enumerate()
        {
            let step = (i as u64 + 1) * 10;
            let ts = 2100 + step * 10;
            st.apply_event(
                &WireEvent::Metric {
                    id: "s1".into(),
                    step: Some(step),
                    total_steps: Some(50),
                    epoch: None,
                    loss: Some(loss),
                    eval_loss: eval_opt,
                    lr: None,
                    grad_norm: None,
                    ts_ms: ts,
                },
                false,
            );
        }
        let info = st.switcher_info().unwrap();
        assert_eq!(info.bg_alert, BackgroundAlertKind::Overfit);

        // Alert (NaN) on s1 keeps s1 in live pool and elevates bg_alert to Alerted
        st.apply_event(
            &WireEvent::Alert {
                id: "s1".into(),
                kind: "nan".into(),
                message: "NaN detected".into(),
                ts_ms: 3000,
            },
            false,
        );
        let info = st.switcher_info().unwrap();
        assert_eq!(info.total, 2);
        assert_eq!(info.bg_alert, BackgroundAlertKind::Alerted);

        assert!(st.cycle_active_session());
        assert_eq!(st.active_id.as_deref(), Some("s1"));
    }

    #[test]
    fn switcher_cycles_recent_history_when_single_or_idle() {
        let mut st = AppState::in_memory();
        for (id, ts) in [("h1", 1000), ("h2", 2000)] {
            st.apply_event(
                &WireEvent::Start {
                    id: id.into(),
                    name: id.into(),
                    cwd: None,
                    cmd: None,
                    ts_ms: ts,
                },
                false,
            );
            st.apply_event(
                &WireEvent::Finish {
                    id: id.into(),
                    exit_code: Some(0),
                    ts_ms: ts + 500,
                },
                false,
            );
        }
        let info = st.switcher_info().expect("two recent sessions");
        assert!(!info.multiple_running);
        assert_eq!(info.total, 2);
        assert_eq!(info.index, Some(1));
        assert!(st.cycle_active_session());
        assert_eq!(st.active_id.as_deref(), Some("h1"));
        assert!(st.cycle_active_session());
        assert_eq!(st.active_id.as_deref(), Some("h2"));
    }
}
