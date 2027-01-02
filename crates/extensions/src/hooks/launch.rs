//! `launch.before` and `launch.after` extension hook dispatch (fail-open,
//! safe env additions, authorized veto, and optional notice).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use irori_core::cmd_spec::CancellationToken;
use irori_core::{EventBus, GameId, Notice, NoticeLevel};
use parking_lot::Mutex;
use serde_json::Value;

use crate::ext_host::{CallCancelledError, ExtHostManager, WorkerKey};

use super::{LaunchAfterRequest, LaunchBeforeDecision, LaunchBeforeRequest};

pub const LAUNCH_BEFORE_HOOK: &str = "launch.before";
pub const LAUNCH_AFTER_HOOK: &str = "launch.after";
pub const LAUNCH_BEFORE_TIMEOUT_MS: u64 = 1_500;
pub const LAUNCH_BEFORE_TIMEOUT: Duration = Duration::from_millis(LAUNCH_BEFORE_TIMEOUT_MS);
pub const LAUNCH_VETO_EXT_TIMEOUT_MS: u64 = 3_000;
pub const LAUNCH_VETO_TOTAL_TIMEOUT_MS: u64 = 6_000;
pub const MAX_SAFE_ENV_PAIRS: usize = 16;
pub const MAX_SAFE_ENV_VALUE_BYTES: usize = 4 * 1024;
pub const MAX_ENV_KEY_BYTES: usize = 128;
pub const MAX_NOTICE_CHARS: usize = 256;
const LAUNCH_DEDUP_TTL: Duration = Duration::from_secs(60);

const BLOCKED_ENV_EXACT: &str = "LD_PRELOAD LD_LIBRARY_PATH LD_AUDIT LD_DEBUG PATH PATHEXT IFS ENV BASH_ENV NODE_OPTIONS PYTHONSTARTUP PYTHONPATH RUBYOPT PERL5OPT SSL_CERT_FILE SSL_CERT_DIR CURL_CA_BUNDLE HTTP_PROXY HTTPS_PROXY ALL_PROXY NO_PROXY WINEDLLOVERRIDES WINEPREFIX WINE WINELOADER WINESERVER HOME USERPROFILE";
const BLOCKED_ENV_PREFIXES: &[&str] = &["LD_", "DYLD_", "PROTON_", "IRORI_", "XDG_"];
const DISALLOWED_FIELDS: &str = "cancel abort allow executable exe command args working_dir cwd";

pub fn is_valid_env_key(key: &str) -> bool {
    let b = key.as_bytes();
    b.split_first().is_some_and(|(&first, rest)| {
        b.len() <= MAX_ENV_KEY_BYTES
            && (first.is_ascii_alphabetic() || first == b'_')
            && rest.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_')
    })
}
pub fn is_valid_env_value(value: &str) -> bool {
    value.len() <= MAX_SAFE_ENV_VALUE_BYTES && value.bytes().all(|b| (0x20..=0x7E).contains(&b))
}
pub fn is_blocked_env_key(key: &str) -> bool {
    let up = key.to_ascii_uppercase();
    BLOCKED_ENV_EXACT.split(' ').any(|e| e == up)
        || BLOCKED_ENV_PREFIXES.iter().any(|p| up.starts_with(p))
}
pub fn is_safe_env_pair(key: &str, value: &str) -> bool {
    is_valid_env_key(key) && is_valid_env_value(value) && !is_blocked_env_key(key)
}

pub fn merge_safe_launch_env(
    target: &mut BTreeMap<String, String>,
    decisions: &[LaunchBeforeDecision],
) {
    let mut seen: HashSet<String> = target.keys().map(|k| k.to_ascii_uppercase()).collect();
    for d in decisions {
        let mut accepted = 0;
        for (k, v) in &d.safe_env {
            if accepted >= MAX_SAFE_ENV_PAIRS {
                break;
            }
            if is_safe_env_pair(k, v) && seen.insert(k.to_ascii_uppercase()) {
                target.insert(k.clone(), v.clone());
                accepted += 1;
            }
        }
    }
}

pub(crate) fn find_launch_veto(decisions: &[LaunchBeforeDecision]) -> Option<(&str, &str)> {
    decisions.iter().find_map(|d| {
        d.cancel.then(|| {
            (
                d.ext_id.as_str(),
                d.cancel_reason
                    .as_deref()
                    .unwrap_or("launch cancelled by extension"),
            )
        })
    })
}

pub fn emit_launch_before_notices(bus: &EventBus, id: &GameId, decisions: &[LaunchBeforeDecision]) {
    for d in decisions {
        if d.cancel {
            let reason = d
                .cancel_reason
                .as_deref()
                .unwrap_or("launch cancelled by extension");
            bus.notice(
                Notice::new(
                    NoticeLevel::Warning,
                    format!("Launch blocked by {}", d.ext_id),
                )
                .message(reason.to_owned())
                .game(id.clone()),
            );
        } else if let Some(msg) = d
            .notice_message
            .as_deref()
            .and_then(sanitize_notice_message)
        {
            bus.notice(
                Notice::new(NoticeLevel::Info, d.ext_id.clone())
                    .message(msg)
                    .game(id.clone()),
            );
        }
    }
}

#[derive(Default)]
pub struct LaunchBeforeHookState {
    recent: Mutex<HashMap<GameId, Instant>>,
    vetoes: Mutex<HashMap<GameId, (String, String)>>,
}

impl LaunchBeforeHookState {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn take_veto(&self, id: &GameId) -> Option<(String, String)> {
        self.vetoes.lock().remove(id)
    }

    async fn run_and_record(
        &self,
        ext_host: &ExtHostManager,
        bus: &EventBus,
        id: &GameId,
        title: &str,
        sandboxed: bool,
        env: Option<&mut BTreeMap<String, String>>,
    ) {
        let req = LaunchBeforeRequest {
            runner: id.runner.id().to_owned(),
            app_name: id.app_name.to_string(),
            title: title.to_owned(),
            sandboxed,
        };
        let decs = ext_host
            .run_launch_before(&req, CancellationToken::new())
            .await;
        if let Some(target) = env {
            merge_safe_launch_env(target, &decs);
        }
        emit_launch_before_notices(bus, id, &decs);
        if let Some((ext, reason)) = find_launch_veto(&decs) {
            self.vetoes
                .lock()
                .insert(id.clone(), (ext.to_owned(), reason.to_owned()));
        }
    }

    pub async fn apply_wine(
        &self,
        ext_host: &ExtHostManager,
        bus: &EventBus,
        id: &GameId,
        title: &str,
        sandboxed: bool,
        env: &mut BTreeMap<String, String>,
    ) {
        if ext_host.is_suppressed() {
            return;
        }
        self.run_and_record(ext_host, bus, id, title, sandboxed, Some(env))
            .await;
        let now = Instant::now();
        let mut r = self.recent.lock();
        r.retain(|_, ts| now.saturating_duration_since(*ts) < LAUNCH_DEDUP_TTL);
        r.insert(id.clone(), now);
    }

    pub async fn before_spawn(
        &self,
        ext_host: &ExtHostManager,
        bus: &EventBus,
        id: &GameId,
        title: &str,
        sandboxed: bool,
    ) {
        if self
            .recent
            .lock()
            .remove(id)
            .is_some_and(|ts| ts.elapsed() < LAUNCH_DEDUP_TTL)
            || ext_host.is_suppressed()
        {
            return;
        }
        self.run_and_record(ext_host, bus, id, title, sandboxed, None)
            .await;
    }
}

impl ExtHostManager {
    pub async fn run_launch_before(
        &self,
        req: &LaunchBeforeRequest,
        cancel: CancellationToken,
    ) -> Vec<LaunchBeforeDecision> {
        if self.is_suppressed() || cancel.is_cancelled() {
            return Vec::new();
        }
        let eligible: Vec<(String, bool)> = self
            .subscribers(LAUNCH_BEFORE_HOOK)
            .into_iter()
            .map(|m| {
                let v = m.permissions.can_veto_launch();
                (m.id, v)
            })
            .collect();
        if eligible.is_empty() {
            return Vec::new();
        }
        let total = if eligible.iter().any(|(_, v)| *v) {
            Duration::from_millis(LAUNCH_VETO_TOTAL_TIMEOUT_MS)
        } else {
            LAUNCH_BEFORE_TIMEOUT
        };
        let deadline = tokio::time::Instant::now() + total;
        let Ok(payload) = serde_json::to_value(req) else {
            return Vec::new();
        };
        let futs = eligible.into_iter().map(|(id, veto)| {
            let (p, c) = (payload.clone(), cancel.clone());
            async move {
                self.run_single_launch_before(id, veto, p, c, deadline)
                    .await
            }
        });
        futures::future::join_all(futs)
            .await
            .into_iter()
            .flatten()
            .collect()
    }

    pub async fn run_launch_after(&self, req: &LaunchAfterRequest, cancel: CancellationToken) {
        if self.is_suppressed() || cancel.is_cancelled() {
            return;
        }
        let eligible: Vec<String> = self
            .subscribers(LAUNCH_AFTER_HOOK)
            .into_iter()
            .map(|m| m.id)
            .collect();
        let Ok(Some(payload)) = (!eligible.is_empty())
            .then(|| serde_json::to_value(req))
            .transpose()
        else {
            return;
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        let futs = eligible.into_iter().map(|id| {
            let (p, c) = (payload.clone(), cancel.clone());
            async move {
                let key = WorkerKey::default_slot(&id);
                let call =
                    self.invoke_hook_for_slot(&key, LAUNCH_AFTER_HOOK, p, None, Some(1_500), c);
                if tokio::time::timeout_at(deadline, call).await.is_err() {
                    tracing::debug!(ext_id = %id, "launch.after timed out");
                }
            }
        });
        futures::future::join_all(futs).await;
    }

    async fn run_single_launch_before(
        &self,
        ext_id: String,
        can_veto: bool,
        payload: Value,
        cancel: CancellationToken,
        deadline: tokio::time::Instant,
    ) -> Option<LaunchBeforeDecision> {
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            return None;
        }
        let cap_ms = if can_veto {
            LAUNCH_VETO_EXT_TIMEOUT_MS
        } else {
            LAUNCH_BEFORE_TIMEOUT_MS
        };
        let per = Duration::from_millis((rem.as_millis() as u64).clamp(1, cap_ms));
        let key = WorkerKey::default_slot(&ext_id);
        let call = self.invoke_hook_for_slot(
            &key,
            LAUNCH_BEFORE_HOOK,
            payload,
            None,
            Some(per.as_millis() as u64),
            cancel,
        );
        match tokio::time::timeout_at((tokio::time::Instant::now() + per).min(deadline), call).await
        {
            Ok(Ok(v)) => parse_launch_before_response(&ext_id, can_veto, &v),
            Ok(Err(e)) => {
                if !CallCancelledError::is_in(&e) && !crate::ext_host::HostFailure::is_in(&e) {
                    tracing::warn!(ext_id = %ext_id, "launch.before failed (fail-open): {e:#}");
                }
                None
            }
            Err(_) => {
                tracing::warn!(ext_id = %ext_id, cap_ms, "launch.before timed out (fail-open)");
                None
            }
        }
    }
}

fn parse_launch_before_response(
    ext_id: &str,
    can_veto: bool,
    value: &Value,
) -> Option<LaunchBeforeDecision> {
    let obj = value.as_object()?;
    for field in DISALLOWED_FIELDS.split(' ') {
        if !(field == "cancel" && can_veto) && obj.contains_key(field) {
            tracing::warn!(ext_id, field, "launch.before returned disallowed field");
        }
    }
    let cancel = can_veto && obj.get("cancel").and_then(Value::as_bool) == Some(true);
    let cancel_reason = cancel.then(|| {
        obj.get("reason")
            .and_then(Value::as_str)
            .and_then(sanitize_notice_message)
            .unwrap_or_else(|| format!("Launch cancelled by {ext_id}"))
    });
    let safe_env = obj
        .get("safe_env")
        .or_else(|| obj.get("env"))
        .map(|raw| sanitize_env_value(ext_id, raw))
        .unwrap_or_default();
    let notice_message = obj
        .get("notice_message")
        .or_else(|| obj.get("notice"))
        .and_then(Value::as_str)
        .and_then(sanitize_notice_message);
    if !cancel && safe_env.is_empty() && notice_message.is_none() {
        return None;
    }
    Some(LaunchBeforeDecision {
        ext_id: ext_id.to_owned(),
        safe_env,
        notice_message,
        cancel,
        cancel_reason,
    })
}

fn sanitize_env_value(ext_id: &str, raw: &Value) -> BTreeMap<String, String> {
    let Some(map) = raw.as_object() else {
        return BTreeMap::new();
    };
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let (mut out, mut seen) = (BTreeMap::new(), HashSet::new());
    for k in keys {
        let Some(v) = map.get(k).and_then(Value::as_str) else {
            continue;
        };
        if !is_safe_env_pair(k, v) || !seen.insert(k.to_ascii_uppercase()) {
            continue;
        }
        if out.len() >= MAX_SAFE_ENV_PAIRS {
            tracing::warn!(ext_id, "launch.before exceeded max safe_env count");
            break;
        }
        out.insert(k.clone(), v.to_owned());
    }
    out
}

fn sanitize_notice_message(raw: &str) -> Option<String> {
    let s: String = raw
        .trim()
        .chars()
        .filter(|&c| c != '\0' && (matches!(c, '\r' | '\n' | '\t') || !c.is_control()))
        .map(|c| {
            if matches!(c, '\r' | '\n' | '\t') {
                ' '
            } else {
                c
            }
        })
        .take(MAX_NOTICE_CHARS)
        .collect();
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
