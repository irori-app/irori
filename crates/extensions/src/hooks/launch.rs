//! `launch.before` pre-launch extension hook dispatch (fail-open, 1.5 s cap,
//! safe environment variable additions and optional notice only).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use irori_core::cmd_spec::CancellationToken;
use irori_core::{EventBus, GameId, Notice, NoticeLevel};
use parking_lot::Mutex;
use serde_json::Value;

use crate::ext_host::{CallCancelledError, ExtHostManager, WorkerKey};

use super::{LaunchBeforeDecision, LaunchBeforeRequest};

/// Hook identifier dispatched to `irori-ext-host` workers.
pub const LAUNCH_BEFORE_HOOK: &str = "launch.before";
/// Strict per-extension wall-clock timeout (1.5 s, fail-open).
pub const LAUNCH_BEFORE_TIMEOUT_MS: u64 = 1_500;
/// Strict per-extension wall-clock timeout duration (1.5 s, fail-open).
pub const LAUNCH_BEFORE_TIMEOUT: Duration = Duration::from_millis(LAUNCH_BEFORE_TIMEOUT_MS);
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

/// Emit informational notices produced by `decisions` on `bus`.
pub fn emit_launch_before_notices(bus: &EventBus, id: &GameId, decisions: &[LaunchBeforeDecision]) {
    for decision in decisions {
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
}

impl LaunchBeforeHookState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Run `launch.before` during Wine env preparation, merging safe env vars
    /// without overwriting existing keys, emitting notices, and recording `id`
    /// so `on_before_spawn` does not invoke the hook a second time.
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
    }

    /// Run `launch.before` right before spawn for launches that did not pass
    /// through `on_wine_env` (native Linux/macOS/Windows games), emitting any
    /// informational notices.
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
    }
}

impl ExtHostManager {
    /// Invoke enabled `launch.before` extension hooks under a strict 1.5 s
    /// per-extension timeout and fail-open environment sanitization policy.
    pub async fn run_launch_before(
        &self,
        req: &LaunchBeforeRequest,
        cancel: CancellationToken,
    ) -> Vec<LaunchBeforeDecision> {
        if self.is_suppressed() || cancel.is_cancelled() {
            return Vec::new();
        }
        let eligible: Vec<String> = self
            .enabled_manifests()
            .into_iter()
            .filter(|m| m.permissions.pre_launch_hook)
            .map(|m| m.id)
            .collect();
        if eligible.is_empty() {
            return Vec::new();
        }
        let payload = match serde_json::to_value(req) {
            Ok(val) => val,
            Err(err) => {
                tracing::warn!("failed to serialize launch.before request (fail-open): {err}");
                return Vec::new();
            }
        };

        let futs = eligible
            .into_iter()
            .map(|ext_id| {
                let payload = payload.clone();
                let cancel = cancel.clone();
                async move { self.run_single_launch_before(ext_id, payload, cancel).await }
            })
            .collect();

        join_all_ordered(futs).await.into_iter().flatten().collect()
    }

    async fn run_single_launch_before(
        &self,
        ext_id: String,
        payload: Value,
        cancel: CancellationToken,
    ) -> Option<LaunchBeforeDecision> {
        let key = WorkerKey::default_slot(&ext_id);
        let call = self.invoke_hook_for_slot(
            &key,
            LAUNCH_BEFORE_HOOK,
            payload,
            None,
            Some(LAUNCH_BEFORE_TIMEOUT_MS),
            cancel,
        );
        match tokio::time::timeout(LAUNCH_BEFORE_TIMEOUT, call).await {
            Ok(Ok(value)) => parse_launch_before_response(&ext_id, &value),
            Ok(Err(err)) => {
                if !CallCancelledError::is_in(&err) {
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
                    timeout_ms = LAUNCH_BEFORE_TIMEOUT_MS,
                    "launch.before hook timed out (fail-open)"
                );
                None
            }
        }
    }
}

fn parse_launch_before_response(ext_id: &str, value: &Value) -> Option<LaunchBeforeDecision> {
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
        if obj.contains_key(field) {
            tracing::warn!(
                ext_id = %ext_id,
                field,
                "launch.before returned disallowed launch modification field; ignoring"
            );
        }
    }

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

    if safe_env.is_empty() && notice_message.is_none() {
        return None;
    }
    Some(LaunchBeforeDecision {
        ext_id: ext_id.to_owned(),
        safe_env,
        notice_message,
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

async fn join_all_ordered<F, T>(futs: Vec<F>) -> Vec<T>
where
    F: Future<Output = T>,
{
    let mut pending: Vec<Option<Pin<Box<F>>>> =
        futs.into_iter().map(|f| Some(Box::pin(f))).collect();
    let mut results: Vec<Option<T>> = (0..pending.len()).map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut all_done = true;
        for (slot, out) in pending.iter_mut().zip(results.iter_mut()) {
            if let Some(fut) = slot.as_mut() {
                match fut.as_mut().poll(cx) {
                    Poll::Ready(val) => {
                        *out = Some(val);
                        *slot = None;
                    }
                    Poll::Pending => {
                        all_done = false;
                    }
                }
            }
        }
        if all_done {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    results.into_iter().flatten().collect()
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
