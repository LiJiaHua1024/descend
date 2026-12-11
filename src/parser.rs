use crate::protocol::{now_ms, WireEvent};

#[derive(Debug, Clone, Default)]
pub struct ParserState {
    next_step: u64,
    last_tqdm_step: Option<u64>,
    last_tqdm_consumed: bool,
    last_total_steps: Option<u64>,
    in_summary_block: bool,
}

impl ParserState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn parse_line(&mut self, session_id: &str, raw_line: &str) -> Vec<WireEvent> {
        let cleaned = strip_ansi(raw_line);
        let line = cleaned.trim();
        if line.is_empty() {
            return Vec::new();
        }

        if self.in_summary_block {
            if line.contains('}') && !line.contains('{') {
                self.in_summary_block = false;
            }
            return Vec::new();
        }

        if is_summary_header(line) {
            if line.contains('{') && !line.contains('}') {
                self.in_summary_block = true;
            }
            return Vec::new();
        }

        if is_summary_line(line) {
            return Vec::new();
        }

        let ts_ms = now_ms();
        let mut events = Vec::new();

        // Detect explicit non-finite / NaN alerts first.
        if let Some(alert_msg) = detect_alert_phrase(line) {
            events.push(WireEvent::Alert {
                id: session_id.to_string(),
                kind: "nan".to_string(),
                message: alert_msg,
                ts_ms,
            });
            return events;
        }

        // Check tqdm progress bar (e.g. ` 35%|███▌ | 53/153 [01:20<02:30, 1.50s/it]`).
        let mut progress_hit = false;
        if let Some((step, total)) = parse_tqdm_progress(line) {
            if self.last_tqdm_step != Some(step) {
                self.last_tqdm_step = Some(step);
                self.last_tqdm_consumed = false;
            }
            if total.is_some() {
                self.last_total_steps = total;
            }
            events.push(WireEvent::Progress {
                id: session_id.to_string(),
                step,
                total_steps: total.or(self.last_total_steps),
                ts_ms,
            });
            progress_hit = true;
        }

        // Parse structured metrics from dict / json / key=value.
        let parsed = if looks_like_dict_or_json(line) {
            parse_dict_or_json_line(line)
        } else {
            parse_kv_line(line)
        };

        if let Some(m) = parsed {
            if m.has_non_finite {
                events.push(WireEvent::Alert {
                    id: session_id.to_string(),
                    kind: "nan".to_string(),
                    message: "Non-finite metric detected".to_string(),
                    ts_ms,
                });
            }

            if m.loss.is_some() || m.eval_loss.is_some() {
                let resolved_step = if let Some(s) = m.step {
                    if s >= self.next_step {
                        self.next_step = s.saturating_add(1);
                    }
                    Some(s)
                } else if m.loss.is_some() {
                    let s = if let Some(tq) = self.last_tqdm_step {
                        if !self.last_tqdm_consumed {
                            self.last_tqdm_consumed = true;
                            self.next_step = tq.saturating_add(1);
                            tq
                        } else {
                            let cur = self.next_step.max(1);
                            self.next_step = cur.saturating_add(1);
                            cur
                        }
                    } else {
                        let cur = self.next_step.max(1);
                        self.next_step = cur.saturating_add(1);
                        cur
                    };
                    Some(s)
                } else {
                    // eval_loss only without step: attach to current step without advancing
                    Some(self.last_tqdm_step.unwrap_or_else(|| self.next_step.saturating_sub(1).max(1)))
                };

                let total_steps = m.total_steps.or(self.last_total_steps);
                if total_steps.is_some() {
                    self.last_total_steps = total_steps;
                }

                events.push(WireEvent::Metric {
                    id: session_id.to_string(),
                    step: resolved_step,
                    total_steps,
                    epoch: m.epoch,
                    loss: m.loss,
                    eval_loss: m.eval_loss,
                    lr: m.lr,
                    grad_norm: m.grad_norm,
                    ts_ms,
                });
            } else if !progress_hit && (m.step.is_some() || m.total_steps.is_some()) {
                if let Some(step) = m.step {
                    events.push(WireEvent::Progress {
                        id: session_id.to_string(),
                        step,
                        total_steps: m.total_steps.or(self.last_total_steps),
                        ts_ms,
                    });
                }
            }
        }

        events
    }
}

/// Splits incoming byte chunks on `\n`, `\r\n`, and bare `\r` (for tqdm updates).
#[derive(Debug, Default)]
pub struct LineSplitter {
    buf: Vec<u8>,
    saw_cr: bool,
}

impl LineSplitter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        for &b in chunk {
            if self.saw_cr {
                self.saw_cr = false;
                if b == b'\n' {
                    continue;
                }
            }
            if b == b'\n' {
                out.push(self.drain_line());
            } else if b == b'\r' {
                self.saw_cr = true;
                out.push(self.drain_line());
            } else {
                self.buf.push(b);
            }
        }
        out
    }

    pub fn finish(&mut self) -> Option<String> {
        if self.buf.is_empty() {
            None
        } else {
            Some(self.drain_line())
        }
    }

    fn drain_line(&mut self) -> String {
        let s = String::from_utf8_lossy(&self.buf).into_owned();
        self.buf.clear();
        s
    }
}

pub fn strip_ansi(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1B {
            i += 1;
            if i < bytes.len() && bytes[i] == b'[' {
                i += 1;
                while i < bytes.len() {
                    let c = bytes[i];
                    i += 1;
                    if (0x40..=0x7E).contains(&c) {
                        break;
                    }
                }
                continue;
            } else if i < bytes.len() && bytes[i] == b']' {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_summary_header(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("summary:") && line.contains('{')
}

fn is_summary_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    const SUMMARY_KEYS: &[&str] = &[
        "first_loss",
        "last_loss",
        "train_runtime",
        "train_samples_per_second",
        "train_steps_per_second",
        "total_flos",
        "train_loss",
    ];
    if SUMMARY_KEYS.iter().any(|k| lower.contains(k)) && !lower.contains("step") && !lower.contains("micro=") {
        // Note: HF final metric dict uses `{'train_runtime': ..., 'train_loss': ...}`
        // while normal step logs use `'loss'` or `'eval_loss'`.
        return !lower.contains("'loss'") && !lower.contains("\"loss\"") && !lower.contains("loss=");
    }
    false
}

fn detect_alert_phrase(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    if lower.contains("non-finite loss")
        || lower.contains("loss is nan")
        || lower.contains("loss=nan")
        || lower.contains("loss: nan")
        || lower.contains("'loss': nan")
        || lower.contains("\"loss\": nan")
        || lower.contains("loss=inf")
        || lower.contains("loss: inf")
        || lower.contains("grad_norm': nan")
        || lower.contains("grad_norm=nan")
    {
        return Some(truncate_msg(line, 120));
    }
    None
}

fn truncate_msg(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}

#[derive(Debug, Default)]
struct ParsedMetrics {
    step: Option<u64>,
    total_steps: Option<u64>,
    epoch: Option<f64>,
    loss: Option<f64>,
    eval_loss: Option<f64>,
    lr: Option<f64>,
    grad_norm: Option<f64>,
    has_non_finite: bool,
}

fn looks_like_dict_or_json(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('{') && t.ends_with('}')
}

fn parse_dict_or_json_line(line: &str) -> Option<ParsedMetrics> {
    let t = line.trim();
    let inner = t.strip_prefix('{')?.strip_suffix('}')?;
    let mut out = ParsedMetrics::default();
    let mut found_any = false;

    for pair in split_top_level(inner, ',') {
        let Some((raw_k, raw_v)) = split_once_outside_quotes(pair, ':') else {
            continue;
        };
        let key = unquote(raw_k.trim()).to_ascii_lowercase();
        let val_str = unquote(raw_v.trim());
        if apply_kv(&mut out, &key, val_str) {
            found_any = true;
        }
    }

    found_any.then_some(out)
}

fn parse_kv_line(line: &str) -> Option<ParsedMetrics> {
    let mut out = ParsedMetrics::default();
    let mut found_any = false;

    // Normalize brackets like `[Epoch 0.50 | step 15]` and `(ep 0.25)` by extracting `step <num>` / `ep <num>`
    let lower = line.to_ascii_lowercase();
    if let Some((step, total)) = extract_step_after_keyword(&lower, "step") {
        out.step = Some(step);
        if total.is_some() {
            out.total_steps = total;
        }
        found_any = true;
    }
    if let Some(ep) = extract_float_after_keyword(&lower, "epoch").or_else(|| extract_float_after_keyword(&lower, "ep")) {
        out.epoch = Some(ep);
    }

    // Scan tokens separated by whitespace, `|`, `,`, `;`, `(` , `)`, `[`, `]`
    for raw_tok in line.split(|c: char| c.is_whitespace() || matches!(c, '|' | ',' | ';' | '(' | ')' | '[' | ']')) {
        let tok = raw_tok.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some((k, v)) = tok.split_once('=') {
            let key = unquote(k.trim()).to_ascii_lowercase();
            let val = unquote(v.trim());
            if apply_kv(&mut out, &key, val) {
                found_any = true;
            }
        } else if let Some((k, v)) = tok.split_once(':') {
            let key = unquote(k.trim()).to_ascii_lowercase();
            let val = unquote(v.trim());
            if apply_kv(&mut out, &key, val) {
                found_any = true;
            }
        }
    }

    // Also handle `loss: 1.23` where space follows colon (`key: value`)
    let chars: Vec<char> = line.chars().collect();
    let mut idx = 0;
    while idx < chars.len() {
        if chars[idx] == ':' && idx > 0 {
            let mut k_start = idx;
            while k_start > 0 && (chars[k_start - 1].is_ascii_alphanumeric() || matches!(chars[k_start - 1], '_' | '-' | '\'' | '"')) {
                k_start -= 1;
            }
            let key_raw: String = chars[k_start..idx].iter().collect();
            let key = unquote(key_raw.trim()).to_ascii_lowercase();
            if is_known_metric_key(&key) {
                let mut v_start = idx + 1;
                while v_start < chars.len() && chars[v_start].is_whitespace() {
                    v_start += 1;
                }
                let mut v_end = v_start;
                while v_end < chars.len() && !chars[v_end].is_whitespace() && !matches!(chars[v_end], ',' | '|' | ';' | ')' | ']' | '}') {
                    v_end += 1;
                }
                if v_end > v_start {
                    let val_raw: String = chars[v_start..v_end].iter().collect();
                    let val = unquote(val_raw.trim());
                    if apply_kv(&mut out, &key, val) {
                        found_any = true;
                    }
                }
            }
        }
        idx += 1;
    }

    found_any.then_some(out)
}

fn is_known_metric_key(k: &str) -> bool {
    matches!(
        k,
        "loss"
            | "train_loss"
            | "tr_loss"
            | "eval_loss"
            | "val_loss"
            | "valid_loss"
            | "validation_loss"
            | "nll"
            | "val_nll"
            | "eval_nll"
            | "lr"
            | "learning_rate"
            | "grad_norm"
            | "gnorm"
            | "step"
            | "global_step"
            | "iter"
            | "micro"
            | "epoch"
            | "ep"
    )
}

fn apply_kv(out: &mut ParsedMetrics, key: &str, raw_val: &str) -> bool {
    let val = raw_val.trim();
    if val.is_empty() {
        return false;
    }
    let lower_v = val.to_ascii_lowercase();
    let is_nan_or_inf = matches!(lower_v.as_str(), "nan" | "inf" | "+inf" | "-inf" | "infinity" | "-infinity");

    match key {
        "loss" | "train_loss" | "tr_loss" => {
            if is_nan_or_inf {
                out.has_non_finite = true;
                return true;
            }
            if let Ok(v) = val.parse::<f64>() {
                if v.is_finite() {
                    out.loss = Some(v);
                    return true;
                } else {
                    out.has_non_finite = true;
                    return true;
                }
            }
        }
        "eval_loss" | "val_loss" | "valid_loss" | "validation_loss" | "nll" | "val_nll" | "eval_nll" => {
            if is_nan_or_inf {
                out.has_non_finite = true;
                return true;
            }
            if let Ok(v) = val.parse::<f64>() {
                if v.is_finite() {
                    out.eval_loss = Some(v);
                    return true;
                } else {
                    out.has_non_finite = true;
                    return true;
                }
            }
        }
        "lr" | "learning_rate" => {
            if let Ok(v) = val.parse::<f64>() {
                if v.is_finite() {
                    out.lr = Some(v);
                    return true;
                }
            }
        }
        "grad_norm" | "gnorm" => {
            if is_nan_or_inf {
                out.has_non_finite = true;
                return true;
            }
            if let Ok(v) = val.parse::<f64>() {
                if v.is_finite() {
                    out.grad_norm = Some(v);
                    return true;
                } else {
                    out.has_non_finite = true;
                    return true;
                }
            }
        }
        "epoch" | "ep" => {
            if let Ok(v) = val.parse::<f64>() {
                if v.is_finite() {
                    out.epoch = Some(v);
                    return true;
                }
            }
        }
        "step" | "global_step" | "iter" | "micro" => {
            if let Some((cur, tot)) = parse_fraction_u64(val) {
                out.step = Some(cur);
                if tot.is_some() {
                    out.total_steps = tot;
                }
                return true;
            }
        }
        _ => {}
    }
    false
}

fn parse_fraction_u64(s: &str) -> Option<(u64, Option<u64>)> {
    if let Some((a, b)) = s.split_once('/') {
        let cur = a.trim().parse::<u64>().ok()?;
        let tot = b.trim().parse::<u64>().ok();
        Some((cur, tot))
    } else {
        let cur = s.trim().parse::<u64>().ok()?;
        Some((cur, None))
    }
}

fn extract_step_after_keyword(lower: &str, kw: &str) -> Option<(u64, Option<u64>)> {
    let bytes = lower.as_bytes();
    let kw_bytes = kw.as_bytes();
    let mut i = 0;
    while i + kw_bytes.len() < bytes.len() {
        if &bytes[i..i + kw_bytes.len()] == kw_bytes {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let next_pos = i + kw_bytes.len();
            let next_ok = next_pos < bytes.len() && matches!(bytes[next_pos], b' ' | b':' | b'=');
            if prev_ok && next_ok {
                let rest = lower[next_pos..].trim_start_matches(|c: char| matches!(c, ' ' | ':' | '='));
                let tok = rest.split(|c: char| !c.is_ascii_digit() && c != '/').next().unwrap_or("");
                if !tok.is_empty() {
                    if let Some(res) = parse_fraction_u64(tok) {
                        return Some(res);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn extract_float_after_keyword(lower: &str, kw: &str) -> Option<f64> {
    let bytes = lower.as_bytes();
    let kw_bytes = kw.as_bytes();
    let mut i = 0;
    while i + kw_bytes.len() < bytes.len() {
        if &bytes[i..i + kw_bytes.len()] == kw_bytes {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let next_pos = i + kw_bytes.len();
            let next_ok = next_pos < bytes.len() && matches!(bytes[next_pos], b' ' | b':' | b'=');
            if prev_ok && next_ok {
                let rest = lower[next_pos..].trim_start_matches(|c: char| matches!(c, ' ' | ':' | '='));
                let tok = rest
                    .split(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | 'e' | 'E' | '+' | '-'))
                    .next()
                    .unwrap_or("");
                if !tok.is_empty() {
                    if let Ok(v) = tok.parse::<f64>() {
                        if v.is_finite() {
                            return Some(v);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn parse_tqdm_progress(line: &str) -> Option<(u64, Option<u64>)> {
    // Typical tqdm: ` 35%|███▌      | 53/153 [01:20<02:30, 1.50s/it]`
    if !line.contains('%') || !line.contains('|') {
        return None;
    }
    let after_last_bar = line.rsplit('|').next()?;
    let before_bracket = after_last_bar.split('[').next()?.trim();
    let tok = before_bracket.split_whitespace().next()?;
    if !tok.contains('/') {
        return None;
    }
    parse_fraction_u64(tok)
}

fn split_top_level(s: &str, delim: char) -> Vec<&str> {
    let mut res = Vec::new();
    let mut quote: Option<char> = None;
    let mut escape = false;
    let mut start = 0;
    for (idx, ch) in s.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if quote.is_some() && ch == '\\' {
            escape = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch == delim {
            res.push(&s[start..idx]);
            start = idx + ch.len_utf8();
        }
    }
    if start <= s.len() {
        res.push(&s[start..]);
    }
    res
}

fn split_once_outside_quotes(s: &str, delim: char) -> Option<(&str, &str)> {
    let mut quote: Option<char> = None;
    let mut escape = false;
    for (idx, ch) in s.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if quote.is_some() && ch == '\\' {
            escape = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch == delim {
            return Some((&s[..idx], &s[idx + ch.len_utf8()..]));
        }
    }
    None
}

fn unquote(s: &str) -> &str {
    let t = s.trim();
    if t.len() >= 2 && ((t.starts_with('\'') && t.ends_with('\'')) || (t.starts_with('"') && t.ends_with('"'))) {
        &t[1..t.len() - 1]
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hf_single_quoted_dict_with_tqdm_step() {
        let mut st = ParserState::new();
        let evs1 = st.parse_line("s1", " 35%|███▌ | 53/153 [01:20<02:30, 1.50s/it]");
        assert_eq!(evs1.len(), 1);
        match &evs1[0] {
            WireEvent::Progress { step, total_steps, .. } => {
                assert_eq!(*step, 53);
                assert_eq!(*total_steps, Some(153));
            }
            _ => panic!("expected progress"),
        }

        let evs2 = st.parse_line("s1", "{'loss': 1.842, 'grad_norm': 0.912, 'learning_rate': 9.8e-05, 'epoch': 0.5}");
        assert_eq!(evs2.len(), 1);
        match &evs2[0] {
            WireEvent::Metric { step, total_steps, loss, grad_norm, lr, epoch, .. } => {
                assert_eq!(*step, Some(53));
                assert_eq!(*total_steps, Some(153));
                assert!((loss.unwrap() - 1.842).abs() < 1e-6);
                assert!((grad_norm.unwrap() - 0.912).abs() < 1e-6);
                assert!((lr.unwrap() - 9.8e-05).abs() < 1e-9);
                assert!((epoch.unwrap() - 0.5).abs() < 1e-6);
            }
            _ => panic!("expected metric"),
        }
    }

    #[test]
    fn parses_coldread_training_and_val_nll() {
        let mut st = ParserState::new();
        let evs1 = st.parse_line(
            "c1",
            "  micro=60/1200 (ep 0.25) loss=1.3412 lr=9.50e-05 peak=6.82GB (14s)",
        );
        assert_eq!(evs1.len(), 1);
        match &evs1[0] {
            WireEvent::Metric { step, total_steps, epoch, loss, lr, .. } => {
                assert_eq!(*step, Some(60));
                assert_eq!(*total_steps, Some(1200));
                assert!((epoch.unwrap() - 0.25).abs() < 1e-6);
                assert!((loss.unwrap() - 1.3412).abs() < 1e-6);
                assert!((lr.unwrap() - 9.5e-5).abs() < 1e-9);
            }
            _ => panic!("expected metric"),
        }

        let evs2 = st.parse_line(
            "c1",
            "[Epoch 0.50 | step 15] val_acc=58.20% top2=81.10% nll=1.0842 top20=80.00% (4.1s) *BEST*",
        );
        assert_eq!(evs2.len(), 1);
        match &evs2[0] {
            WireEvent::Metric { step, epoch, eval_loss, .. } => {
                assert_eq!(*step, Some(15));
                assert!((epoch.unwrap() - 0.50).abs() < 1e-6);
                assert!((eval_loss.unwrap() - 1.0842).abs() < 1e-6);
            }
            _ => panic!("expected eval metric"),
        }
    }

    #[test]
    fn ignores_summary_block_and_summary_keys() {
        let mut st = ParserState::new();
        assert!(st.parse_line("s1", "[V5-9B] SUMMARY: {").is_empty());
        assert!(st.parse_line("s1", "  \"first_loss\": 2.1,").is_empty());
        assert!(st.parse_line("s1", "  \"last_loss\": 1.1,").is_empty());
        assert!(st.parse_line("s1", "  \"train_loss\": 1.4").is_empty());
        assert!(st.parse_line("s1", "}").is_empty());

        // Standalone HF train summary dict
        assert!(st.parse_line("s1", "{'train_runtime': 120.3, 'train_loss': 1.24}").is_empty());
        // Normal metric afterward still parses
        let evs = st.parse_line("s1", "{\"step\": 2, \"loss\": 1.25}");
        assert_eq!(evs.len(), 1);
    }

    #[test]
    fn detects_nan_and_strips_ansi_and_cr() {
        let mut splitter = LineSplitter::new();
        let lines = splitter.push(b"\x1b[32mstep=10 loss=1.5\x1b[0m\r\n  [WARN] non-finite loss at micro=11\r");
        assert_eq!(lines.len(), 2);

        let mut st = ParserState::new();
        let ev1 = st.parse_line("s1", &lines[0]);
        assert!(matches!(ev1[0], WireEvent::Metric { step: Some(10), .. }));

        let ev2 = st.parse_line("s1", &lines[1]);
        assert!(matches!(ev2[0], WireEvent::Alert { .. }));
    }
}
