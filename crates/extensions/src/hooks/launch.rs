//! `launch.before` pre-launch extension hook dispatch (fail-open, 1.5 s cap,
//! safe environment variable additions and optional notice only).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use irori_core::cmd_spec::CancellationToken;
use irori_core::{EventBus, GameId, Notice, NoticeLevel};
use parking_lot::Mutex;
use serde_json::Value;

use crate::ext_host::{CallCancelledError, ExtHostManager, WorkerKey};

use super::{LaunchAfterRequest, LaunchBeforeDecision, LaunchBeforeRequest};

/// Hook identifier dispatched to `irori-ext-host` workers.
pub const LAUNCH_BEFORE_HOOK: &str = "launch.before";
/// Post-session hook identifier dispatched after a game exits.
pub const LAUNCH_AFTER_HOOK: &str = "launch.after";
/// Shared wall-clock timeout for non-veto hooks (1.5 s, fail-open).
pub const LAUNCH_BEFORE_TIMEOUT_MS: u64 = 1_500;
/// Shared wall-clock timeout duration (1.5 s, fail-open).
pub const LAUNCH_BEFORE_TIMEOUT: Duration = Duration::from_millis(LAUNCH_BEFORE_TIMEOUT_MS);
/// Per-extension fail-open timeout when `permissions.launch.veto` is granted (3 s).
pub const LAUNCH_VETO_EXT_TIMEOUT_MS: u64 = 3_000;
/// Global fail-open timeout across all `launch.before` hooks when veto hooks exist (6 s).
pub const LAUNCH_VETO_TOTAL_TIMEOUT_MS: u64 = 6_000;
/// Maximum safe environment variable pairs accepted per extension.
pub const MAX_SAFE_ENV_PAIRS: usize = 16;
/// Maximum byte length accepted for a single safe environment variable value.
pub const MAX_SAFE_ENV_VALUE_BYTES: usize = 4 * 1024;
/// Maximum byte length accepted for an environment variable key.
pub const MAX_ENV_KEY_BYTES: usize = 128;
/// Maximum Unicode scalar values kept in an optional informational notice.
pub const MAX_NOTICE_CHARS: usize = 256;

const LAUNCH_DEDUP_TTL: Duration = Duration::from_secs(60);

const BLOCKED_ENV_EXACT: &[&str] = &[
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "LD_AUDIT",
    "LD_DEBUG",
    "PATH",
    "PATHEXT",
    "IFS",
    "ENV",
    "BASH_ENV",
    "NODE_OPTIONS",
    "PYTHONSTARTUP",
    "PYTHONPATH",
    "RUBYOPT",
    "PERL5OPT",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CURL_CA_BUNDLE",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "WINEDLLOVERRIDES",
    "WINEPREFIX",
    "WINE",
    "WINELOADER",
    "WINESERVER",
    "HOME",
    "USERPROFILE",
];

const BLOCKED_ENV_PREFIXES: &[&str] = &["LD_", "DYLD_", "PROTON_", "IRORI_", "XDG_"];

const DISALLOWED_RESPONSE_FIELDS: &[&str] = &[
    "cancel",
    "abort",
    "allow",
    "executable",
    "exe",
    "command",
    "args",
    "working_dir",
    "cwd",
];

/// Returns `true` when `key` is a syntactically valid ASCII environment
/// variable name (`[A-Za-z_][A-Za-z0-9_]*`, non-empty, <= 128 bytes).
pub fn is_valid_env_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_ENV_KEY_BYTES {
        return false;
    }
    let Some((&first, rest)) = bytes.split_first() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && rest.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Returns `true` when `value` is <= 4 KiB and contains only printable ASCII
/// characters (`0x20..=0x7E`, excluding NUL, control chars, and non-ASCII).
pub fn is_valid_env_value(value: &str) -> bool {
    value.len() <= MAX_SAFE_ENV_VALUE_BYTES && value.bytes().all(|b| (0x20..=0x7E).contains(&b))
}

/// Returns `true` when `key` matches any dangerous/protected environment
/// variable name or prefix (case-insensitive).
pub fn is_blocked_env_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    BLOCKED_ENV_EXACT.contains(&upper.as_str())
        || BLOCKED_ENV_PREFIXES
            .iter()
            .any(|prefix| upper.starts_with(prefix))
}

/// Returns `true` when `(key, value)` passes key syntax, printable ASCII value,
/// size ceiling, and dangerous env blocklist checks.
pub fn is_safe_env_pair(key: &str, value: &str) -> bool {
    is_valid_env_key(key) && is_valid_env_value(value) && !is_blocked_env_key(key)
}

/// Merge sanitized `safe_env` entries from `decisions` into `target` without
/// overwriting any existing entry (checked case-insensitively) or inserting
/// blocked/invalid pairs.
pub fn merge_safe_launch_env(
    target: &mut BTreeMap<String, String>,
    decisions: &[LaunchBeforeDecision],
) {
    let mut existing_upper: HashSet<String> =
        target.keys().map(|k| k.to_ascii_uppercase()).collect();
    for decision in decisions {
        let mut accepted = 0usize;
        for (key, value) in &decision.safe_env {
            if accepted >= MAX_SAFE_ENV_PAIRS {
                break;
            }
            if !is_safe_env_pair(key, value) {
                continue;
            }
            let upper = key.to_ascii_uppercase();
            if existing_upper.contains(&upper) {
                continue;
            }
            existing_upper.insert(upper);
            target.insert(key.clone(), value.clone());
            accepted += 1;
        }
    }
}

/// Returns the first authorized veto `(ext_id, reason)` from `decisions`, if any.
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

/// Emit informational notices produced by `decisions` on `bus`.
pub fn emit_launch_before_notices(bus: &EventBus, id: &GameId, decisions: &[LaunchBeforeDecision]) {
    for decision in decisions {
        if decision.cancel {
            let reason = decision
                .cancel_reason
                .as_deref()
                .unwrap_or("launch cancelled by extension");
            bus.notice(
                Notice::new(
                    NoticeLevel::Warning,
                    format!("Launch blocked by {}", decision.ext_id),
                )
                .message(reason.to_owned())
                .game(id.clone()),
            );
            continue;
        }
        let Some(raw) = decision.notice_message.as_deref() else {
            continue;
        };
        if let Some(msg) = sanitize_notice_message(raw) {
            bus.notice(
                Notice::new(NoticeLevel::Info, decision.ext_id.clone())
                    .message(msg)
                    .game(id.clone()),
            );
        }
    }
}

/// Coordinates `launch.before` execution across Wine (`apply_wine_env`) and
/// native (`before_spawn`) launch stages so each game launch invokes
/// `launch.before` at most once and always fails open.
#[derive(Default)]
pub struct LaunchBeforeHookState {
    recent: Mutex<HashMap<GameId, Instant>>,
    vetoes: Mutex<HashMap<GameId, (String, String)>>,
}

impl LaunchBeforeHookState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take and clear any authorized `launch.before` veto recorded for `id`.
    pub fn take_veto(&self, id: &GameId) -> Option<(String, String)> {
        self.vetoes.lock().remove(id)
    }

    /// Run `launch.before` during Wine env preparation, merging safe env vars
    /// without overwriting existing keys, emitting notices, and recording `id`
    /// (and any authorized veto) so `before_spawn` does not invoke it twice.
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
        let req = LaunchBeforeRequest {
            runner: id.runner.id().to_owned(),
            app_name: id.app_name.to_string(),
            title: title.to_owned(),
            sandboxed,
        };
        let decisions = ext_host
            .run_launch_before(&req, CancellationToken::new())
            .await;
        merge_safe_launch_env(env, &decisions);
        emit_launch_before_notices(bus, id, &decisions);
        let now = Instant::now();
        let mut recent = self.recent.lock();
        recent.retain(|_, ts| now.saturating_duration_since(*ts) < LAUNCH_DEDUP_TTL);
        recent.insert(id.clone(), now);
        if let Some((ext, reason)) = find_launch_veto(&decisions) {
            self.vetoes
                .lock()
                .insert(id.clone(), (ext.to_owned(), reason.to_owned()));
        }
    }

    /// Run `launch.before` right before spawn for launches that did not pass
    /// through `apply_wine`, emitting notices and recording any authorized veto.
    pub async fn before_spawn(
        &self,
        ext_host: &ExtHostManager,
        bus: &EventBus,
        id: &GameId,
        title: &str,
        sandboxed: bool,
    ) {
        let already_ran = self
            .recent
            .lock()
            .remove(id)
            .is_some_and(|ts| ts.elapsed() < LAUNCH_DEDUP_TTL);
        if already_ran || ext_host.is_suppressed() {
            return;
        }
        let req = LaunchBeforeRequest {
            runner: id.runner.id().to_owned(),
            app_name: id.app_name.to_string(),
            title: title.to_owned(),
            sandboxed,
        };
        let decisions = ext_host
            .run_launch_before(&req, CancellationToken::new())
            .await;
        emit_launch_before_notices(bus, id, &decisions);
        if let Some((ext, reason)) = find_launch_veto(&decisions) {
            self.vetoes
                .lock()
                .insert(id.clone(), (ext.to_owned(), reason.to_owned()));
        }
    }
}

impl ExtHostManager {
    /// Invoke enabled `launch.before` extension hooks under a strict fail-open
    /// timeout (1.5 s default, or 3 s/ext and 6 s total when veto hooks exist).
    pub async fn run_launch_before(
        &self,
        req: &LaunchBeforeRequest,
        cancel: CancellationToken,
    ) -> Vec<LaunchBeforeDecision> {
        if self.is_suppressed() || cancel.is_cancelled() {
            return Vec::new();
        }
        let eligible: Vec<(String, bool)> = self
            .subscribers("launch.before")
            .into_iter()
            .map(|m| {
                let can_veto = m.permissions.can_veto_launch();
                (m.id, can_veto)
            })
            .collect();
        if eligible.is_empty() {
            return Vec::new();
        }
        let has_veto = eligible.iter().any(|(_, v)| *v);
        let total_budget = if has_veto {
            Duration::from_millis(LAUNCH_VETO_TOTAL_TIMEOUT_MS)
        } else {
            LAUNCH_BEFORE_TIMEOUT
        };
        let deadline = tokio::time::Instant::now() + total_budget;
        let payload = match serde_json::to_value(req) {
            Ok(val) => val,
            Err(err) => {
                tracing::warn!("failed to serialize launch.before request (fail-open): {err}");
                return Vec::new();
            }
        };

        let futs = eligible.into_iter().map(|(ext_id, can_veto)| {
            let payload = payload.clone();
            let cancel = cancel.clone();
            async move {
                self.run_single_launch_before(ext_id, can_veto, payload, cancel, deadline)
                    .await
            }
        });
        // join_all preserves the registry's ID order, so conflicting keys
        // have the same winner regardless of completion order.
        futures::future::join_all(futs)
            .await
            .into_iter()
            .flatten()
            .collect()
    }

    /// Invoke enabled `launch.after` post-session extension hooks (fail-open).
    pub async fn run_launch_after(&self, req: &LaunchAfterRequest, cancel: CancellationToken) {
        if self.is_suppressed() || cancel.is_cancelled() {
            return;
        }
        let eligible: Vec<String> = self
            .subscribers(LAUNCH_AFTER_HOOK)
            .into_iter()
            .map(|m| m.id)
            .collect();
        if eligible.is_empty() {
            return;
        }
        let Ok(payload) = serde_json::to_value(req) else {
            return;
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        let futs = eligible.into_iter().map(|ext_id| {
            let payload = payload.clone();
            let cancel = cancel.clone();
            async move {
                let key = WorkerKey::default_slot(&ext_id);
                let call = self.invoke_hook_for_slot(
                    &key,
                    LAUNCH_AFTER_HOOK,
                    payload,
                    None,
                    Some(1_500),
                    cancel,
                );
                if tokio::time::timeout_at(deadline, call).await.is_err() {
                    tracing::debug!(ext_id = %ext_id, "launch.after hook timed out");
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
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return None;
        }
        let cap_ms = if can_veto {
            LAUNCH_VETO_EXT_TIMEOUT_MS
        } else {
            LAUNCH_BEFORE_TIMEOUT_MS
        };
        let per_ext = Duration::from_millis((remaining.as_millis() as u64).clamp(1, cap_ms));
        let ext_deadline = (tokio::time::Instant::now() + per_ext).min(deadline);
        let key = WorkerKey::default_slot(&ext_id);
        let call = self.invoke_hook_for_slot(
            &key,
            LAUNCH_BEFORE_HOOK,
            payload,
            None,
            Some(per_ext.as_millis() as u64),
            cancel,
        );
        match tokio::time::timeout_at(ext_deadline, call).await {
            Ok(Ok(value)) => parse_launch_before_response(&ext_id, can_veto, &value),
            Ok(Err(err)) => {
                if !CallCancelledError::is_in(&err) && !crate::ext_host::HostFailure::is_in(&err) {
                    tracing::warn!(
                        ext_id = %ext_id,
                        "launch.before hook failed (fail-open): {err:#}"
                    );
                }
                None
            }
            Err(_elapsed) => {
                tracing::warn!(
                    ext_id = %ext_id,
                    timeout_ms = cap_ms,
                    "launch.before hook timed out (fail-open)"
                );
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
    if value.is_null() {
        return None;
    }
    let Some(obj) = value.as_object() else {
        tracing::warn!(
            ext_id = %ext_id,
            "launch.before returned non-object JSON payload; ignoring (fail-open)"
        );
        return None;
    };

    for &field in DISALLOWED_RESPONSE_FIELDS {
        if field == "cancel" && can_veto {
            continue;
        }
        if obj.contains_key(field) {
            tracing::warn!(
                ext_id = %ext_id,
                field,
                "launch.before returned disallowed launch modification field; ignoring"
            );
        }
    }

    let cancel = can_veto && obj.get("cancel").and_then(Value::as_bool) == Some(true);
    let cancel_reason = if cancel {
        obj.get("reason")
            .and_then(Value::as_str)
            .and_then(sanitize_notice_message)
            .or_else(|| Some(format!("Launch cancelled by {ext_id}")))
    } else {
        None
    };

    let safe_env = obj
        .get("safe_env")
        .or_else(|| obj.get("env"))
        .map(|raw| sanitize_env_value(ext_id, raw))
        .unwrap_or_default();

    let notice_message = obj
        .get("notice_message")
        .or_else(|| obj.get("notice"))
        .and_then(|raw| match raw {
            Value::Null => None,
            Value::String(s) => sanitize_notice_message(s),
            _ => {
                tracing::warn!(
                    ext_id = %ext_id,
                    "launch.before returned non-string notice_message; ignoring"
                );
                None
            }
        });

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
    if raw.is_null() {
        return BTreeMap::new();
    }
    let Some(map) = raw.as_object() else {
        tracing::warn!(
            ext_id = %ext_id,
            "launch.before returned non-object safe_env; ignoring"
        );
        return BTreeMap::new();
    };

    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();

    let mut out = BTreeMap::new();
    let mut seen_upper = HashSet::new();
    let mut overflow_logged = false;

    for key in keys {
        let Some(val) = map.get(key).and_then(Value::as_str) else {
            tracing::warn!(
                ext_id = %ext_id,
                env_key = %key,
                "launch.before returned non-string env value; rejecting"
            );
            continue;
        };
        if !is_valid_env_key(key) {
            tracing::warn!(
                ext_id = %ext_id,
                "launch.before returned invalid env key; rejecting"
            );
            continue;
        }
        if is_blocked_env_key(key) {
            tracing::warn!(
                ext_id = %ext_id,
                env_key = %key,
                "launch.before attempted to set blocked env var; rejecting"
            );
            continue;
        }
        if !is_valid_env_value(val) {
            tracing::warn!(
                ext_id = %ext_id,
                env_key = %key,
                "launch.before returned invalid or oversized env value; rejecting"
            );
            continue;
        }
        let upper = key.to_ascii_uppercase();
        if !seen_upper.insert(upper) {
            continue;
        }
        if out.len() >= MAX_SAFE_ENV_PAIRS {
            if !overflow_logged {
                tracing::warn!(
                    ext_id = %ext_id,
                    limit = MAX_SAFE_ENV_PAIRS,
                    "launch.before exceeded max safe_env pair count; dropping excess entries"
                );
                overflow_logged = true;
            }
            continue;
        }
        out.insert(key.clone(), val.to_owned());
    }
    out
}

fn sanitize_notice_message(raw: &str) -> Option<String> {
    let input = raw.trim();
    if input.is_empty() {
        return None;
    }
    let mut cleaned = String::with_capacity(input.len().min(MAX_NOTICE_CHARS));
    let mut count = 0usize;
    for ch in input.chars() {
        if ch == '\0' {
            continue;
        }
        let mapped = if ch == '\r' || ch == '\n' || ch == '\t' {
            ' '
        } else if ch.is_control() {
            continue;
        } else {
            ch
        };
        if count >= MAX_NOTICE_CHARS {
            break;
        }
        cleaned.push(mapped);
        count += 1;
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
