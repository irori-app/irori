//! JSON output, progress-stream, QR login, and error parsers for the external
//! `aurelia` CLI.

use anyhow::{Context as _, Result, anyhow, bail};
use irori_core::AureliaAuthRequired;
use irori_core::install::{InstallProgress, ProgressSink};
use serde_json::Value;

use super::types::{AureliaQrEvent, AureliaQrLoginResult};

/// Aurelia exit code for `ErrorKind::AuthRequired`.
pub(super) const AUTH_REQUIRED_EXIT_CODE: i32 = 77;

pub(super) fn handle_progress_line(
    line: &str,
    progress: &ProgressSink,
    step: &(dyn Fn(&str) + Send + Sync),
) {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return;
    }
    let Ok(val) = irori_core_io::json_store::from_str::<Value>(trimmed) else {
        return;
    };
    if val.get("event").and_then(Value::as_str) != Some("progress") {
        return;
    }
    if let Some(state) = val.get("state").and_then(Value::as_str) {
        let label = match state {
            "queued" => "Queued",
            "verifying" => "Verifying files",
            "moving" => "Finalizing",
            _ => "Downloading",
        };
        step(label);
    }
    let done = val.get("bytes_downloaded").and_then(Value::as_u64);
    let total = val.get("total_bytes").and_then(Value::as_u64);
    let percent = val
        .get("percent")
        .and_then(Value::as_f64)
        .map(|p| (p as f32).clamp(0.0, 100.0))
        .or_else(|| match (done, total) {
            (Some(d), Some(t)) if t > 0 => {
                Some(((d as f64 / t as f64) * 100.0).clamp(0.0, 100.0) as f32)
            }
            _ => None,
        });
    let speed = val
        .get("speed_bps")
        .or_else(|| val.get("bytes_per_sec"))
        .and_then(Value::as_f64)
        .map(|v| v.max(0.0) as u64);
    let eta = val.get("eta_seconds").and_then(Value::as_u64);
    progress(InstallProgress {
        percent,
        bytes_done: done,
        bytes_total: total,
        eta_secs: eta,
        download_speed: speed,
        ..Default::default()
    });
}

pub(super) fn handle_qr_event_line(line: &str, on_event: &mut impl FnMut(AureliaQrEvent)) {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return;
    }
    let Ok(val) = irori_core_io::json_store::from_str::<Value>(trimmed) else {
        return;
    };
    match val.get("event").and_then(Value::as_str) {
        Some("qr_challenge") => {
            if let Some(url) = val
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|u| !u.is_empty())
            {
                on_event(AureliaQrEvent::Challenge(url.to_string()));
            }
        }
        Some("qr_scanned") => on_event(AureliaQrEvent::Scanned),
        _ => {}
    }
}

pub(super) fn parse_qr_login_output(
    stdout: &str,
    stderr: &str,
    code: Option<i32>,
) -> Result<AureliaQrLoginResult> {
    // On approval Aurelia prints `{"logged_in":true,"account":...}` followed by
    // a single NDJSON `{"event":"result","ok":true,"type":"approved",...}` line.
    for line in stdout.lines().rev() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(v) = irori_core_io::json_store::from_str::<Value>(trimmed) else {
            continue;
        };
        if v.get("event").and_then(Value::as_str) == Some("result") {
            if v.get("ok").and_then(Value::as_bool) == Some(true) {
                let account = v
                    .get("account")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let steam_id = v.get("steam_id").and_then(Value::as_u64);
                return Ok(AureliaQrLoginResult { account, steam_id });
            }
            let msg = v
                .get("error")
                .or_else(|| v.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("QR login failed");
            let error_type = v.get("type").and_then(Value::as_str);
            let hint = v.get("hint").and_then(Value::as_str).map(str::to_string);
            if error_type == Some("auth_required") || code == Some(AUTH_REQUIRED_EXIT_CODE) {
                return Err(AureliaAuthRequired::new(format!("Aurelia: {msg}"), hint).into());
            }
            return Err(anyhow!("Aurelia: {msg}"));
        }
    }
    if code == Some(0) {
        if let Ok(v) = irori_core_io::json_store::from_str::<Value>(stdout.trim())
            && v.get("logged_in").and_then(Value::as_bool) == Some(true)
        {
            let account = v
                .get("account")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let steam_id = v.get("steam_id").and_then(Value::as_u64);
            return Ok(AureliaQrLoginResult { account, steam_id });
        }
        return Ok(AureliaQrLoginResult::default());
    }
    Err(parse_error(stdout, stderr, code))
}

pub(super) fn parse_command_json<T: serde::de::DeserializeOwned>(
    stdout: &str,
    stderr: &str,
    code: Option<i32>,
    what: &str,
) -> Result<T> {
    if code != Some(0) {
        return Err(parse_error(stdout, stderr, code));
    }
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        bail!("Aurelia returned empty output for {what}");
    }
    irori_core_io::json_store::from_str(trimmed)
        .with_context(|| format!("Couldn't parse Aurelia JSON output for {what}"))
}

pub(super) fn parse_error(stdout: &str, stderr: &str, code: Option<i32>) -> anyhow::Error {
    for stream in [stderr, stdout] {
        for line in stream.lines().rev() {
            let trimmed = line.trim();
            if trimmed.starts_with('{')
                && let Ok(v) = irori_core_io::json_store::from_str::<Value>(trimmed)
                && let Some(msg) = v
                    .get("error")
                    .or_else(|| v.get("message"))
                    .and_then(Value::as_str)
            {
                let error_type = v.get("type").and_then(Value::as_str);
                let hint = v.get("hint").and_then(Value::as_str).map(str::to_string);
                if error_type == Some("auth_required") || code == Some(AUTH_REQUIRED_EXIT_CODE) {
                    return AureliaAuthRequired::new(format!("Aurelia: {msg}"), hint).into();
                }
                return anyhow!("Aurelia: {msg}");
            }
        }
    }
    if code == Some(AUTH_REQUIRED_EXIT_CODE) {
        let plain = stderr.trim();
        let msg = if plain.is_empty() {
            "Aurelia: not logged in".to_string()
        } else {
            format!("Aurelia: {plain}")
        };
        return AureliaAuthRequired::new(msg, Some("run `aurelia login`".into())).into();
    }
    let code_label = code.map_or_else(|| "signal".to_string(), |c| c.to_string());
    let plain = stderr.trim();
    if !plain.is_empty() {
        return anyhow!("Aurelia failed (exit {code_label}): {plain}");
    }
    anyhow!("Aurelia exited with status {code_label}")
}
