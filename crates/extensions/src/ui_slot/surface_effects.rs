//! Declarative side effects returned by `ui.surface` turns and their strict
//! host-side validation caps and gesture rules.

use std::collections::BTreeMap;

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use super::{SurfaceTone, sanitize_clean_text};

pub const MAX_EFFECTS: usize = 32;
pub const MAX_SCHEDULES: usize = 8;
pub const MAX_JOBS: usize = 8;
pub const MAX_MOVES: usize = 8;
pub const MIN_SCHEDULE_MS: u64 = 100;
pub const MAX_SCHEDULE_MS: u64 = 3_600_000;
pub const MAX_TOAST_CHARS: usize = 500;
pub const MAX_ROUTE_CHARS: usize = 256;
pub const MAX_EFFECT_ARGS_BYTES: usize = 64 * 1024;
pub const MAX_EFFECT_BODY_BYTES: usize = 256 * 1024;
pub const MAX_EFFECT_HEADERS: usize = 16;

/// Declarative side-effect executed by the host outside the GPUI UI thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "effect",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SurfaceEffect {
    Http {
        request_id: String,
        method: String,
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        local: bool,
        #[serde(default)]
        redirect: Option<String>,
    },
    PickFolder {
        pick_id: String,
        on_result: String,
    },
    PickFile {
        pick_id: String,
        #[serde(default)]
        filters: Vec<String>,
        on_result: String,
    },
    Schedule {
        delay_ms: u64,
        action: String,
    },
    StartJob {
        job_id: String,
        handler: String,
        #[serde(default)]
        args: Value,
    },
    Toast {
        message: String,
        #[serde(default)]
        tone: SurfaceTone,
    },
    Close,
    Navigate {
        route: String,
    },
    OpenMetadataEditor {
        game_key: String,
    },
    OpenCovers {
        game_key: String,
    },
    OpenGameSettings {
        game_key: String,
    },
    OpenSurface {
        surface: String,
        #[serde(default)]
        args: Value,
    },
    AuthWebSignIn {
        login_id: String,
        on_complete: String,
    },
    MoveDir {
        move_id: String,
        src_handle: String,
        src_rel: String,
        dest_handle: String,
        dest_name: String,
        #[serde(default)]
        on_progress: Option<String>,
        on_done: String,
    },
}

impl SurfaceEffect {
    /// Whether this effect requires a direct user gesture (click/keypress).
    pub const fn needs_gesture(&self) -> bool {
        matches!(
            self,
            Self::MoveDir { .. }
                | Self::PickFolder { .. }
                | Self::PickFile { .. }
                | Self::AuthWebSignIn { .. }
                | Self::OpenMetadataEditor { .. }
                | Self::OpenCovers { .. }
                | Self::OpenGameSettings { .. }
                | Self::OpenSurface { .. }
                | Self::Navigate { .. }
        )
    }
}

fn id_ok(what: &str, v: &str) -> Result<()> {
    ensure!(
        !v.is_empty()
            && v.len() <= 128
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':')),
        "effect: {what} is not a valid identifier"
    );
    Ok(())
}

fn json_ok(what: &str, v: &Value, max: usize) -> Result<()> {
    ensure!(
        serde_json::to_vec(v)?.len() <= max,
        "effect: {what} exceeds {max} bytes"
    );
    Ok(())
}

fn check_http(
    request_id: &str,
    method: &str,
    url: &str,
    headers: &BTreeMap<String, String>,
    body: Option<&str>,
    local: bool,
    redirect: Option<&str>,
) -> Result<()> {
    id_ok("requestId", request_id)?;
    ensure!(
        redirect.is_none_or(|m| matches!(m, "follow" | "manual")),
        "effect: invalid redirect"
    );
    ensure!(
        matches!(method, "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD"),
        "effect: unsupported HTTP method"
    );
    ensure!(
        url.chars().count() <= 2048 && !url.chars().any(|c| c.is_control() || c.is_whitespace()),
        "effect: invalid HTTP URL"
    );
    let parsed = Url::parse(url).map_err(|e| anyhow::anyhow!("effect: invalid HTTP URL: {e}"))?;
    let scheme_ok = parsed.scheme() == "https" || (local && parsed.scheme() == "http");
    ensure!(
        scheme_ok
            && parsed.host_str().is_some()
            && parsed.username().is_empty()
            && parsed.password().is_none(),
        "effect: disallowed HTTP URL"
    );
    ensure!(
        headers.len() <= MAX_EFFECT_HEADERS,
        "effect: too many HTTP headers"
    );
    for (k, v) in headers {
        ensure!(
            !k.is_empty()
                && k.len() <= 64
                && k.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                && v.len() <= 1024
                && !v.chars().any(char::is_control),
            "effect: invalid HTTP header `{k}`"
        );
    }
    ensure!(
        body.is_none_or(|b| b.len() <= MAX_EFFECT_BODY_BYTES),
        "effect: HTTP body too large"
    );
    Ok(())
}

/// Validate every effect returned by a single surface frame.
pub(crate) fn validate_effects(effects: &[SurfaceEffect]) -> Result<()> {
    ensure!(
        effects.len() <= MAX_EFFECTS,
        "effect: frame exceeds limit of {MAX_EFFECTS}"
    );
    let (mut sched, mut jobs, mut moves) = (0usize, 0usize, 0usize);
    for effect in effects {
        match effect {
            SurfaceEffect::Http {
                request_id,
                method,
                url,
                headers,
                body,
                local,
                redirect,
            } => {
                check_http(
                    request_id,
                    method,
                    url,
                    headers,
                    body.as_deref(),
                    *local,
                    redirect.as_deref(),
                )?;
            }
            SurfaceEffect::PickFolder { pick_id, on_result } => {
                id_ok("pickId", pick_id)?;
                id_ok("onResult", on_result)?;
            }
            SurfaceEffect::PickFile {
                pick_id,
                filters,
                on_result,
            } => {
                id_ok("pickId", pick_id)?;
                id_ok("onResult", on_result)?;
                ensure!(
                    filters.len() <= 16
                        && filters.iter().all(|f| (1..=10).contains(&f.len())
                            && f.bytes().all(|b| b.is_ascii_alphanumeric())),
                    "effect: invalid pickFile filters"
                );
            }
            SurfaceEffect::Schedule { delay_ms, action } => {
                sched += 1;
                ensure!(
                    sched <= MAX_SCHEDULES,
                    "effect: more than {MAX_SCHEDULES} schedules"
                );
                id_ok("action", action)?;
                ensure!(
                    (MIN_SCHEDULE_MS..=MAX_SCHEDULE_MS).contains(delay_ms),
                    "effect: schedule delayMs out of bounds"
                );
            }
            SurfaceEffect::StartJob {
                job_id,
                handler,
                args,
            } => {
                jobs += 1;
                ensure!(jobs <= MAX_JOBS, "effect: more than {MAX_JOBS} jobs");
                id_ok("jobId", job_id)?;
                id_ok("handler", handler)?;
                json_ok("startJob.args", args, MAX_EFFECT_ARGS_BYTES)?;
            }
            SurfaceEffect::Toast { message, .. } => {
                ensure!(!message.trim().is_empty(), "effect: toast message is empty");
                sanitize_clean_text("toast.message", message, MAX_TOAST_CHARS, false)?;
            }
            SurfaceEffect::Close => {}
            SurfaceEffect::Navigate { route } => {
                ensure!(!route.trim().is_empty(), "effect: navigate route is empty");
                sanitize_clean_text("navigate.route", route, MAX_ROUTE_CHARS, false)?;
            }
            SurfaceEffect::OpenMetadataEditor { game_key }
            | SurfaceEffect::OpenCovers { game_key }
            | SurfaceEffect::OpenGameSettings { game_key } => {
                ensure!(!game_key.trim().is_empty(), "effect: gameKey is empty");
                sanitize_clean_text("gameKey", game_key, 256, false)?;
            }
            SurfaceEffect::OpenSurface { surface, args } => {
                id_ok("surface", surface)?;
                json_ok("openSurface.args", args, MAX_EFFECT_ARGS_BYTES)?;
            }
            SurfaceEffect::AuthWebSignIn {
                login_id,
                on_complete,
            } => {
                id_ok("loginId", login_id)?;
                id_ok("onComplete", on_complete)?;
            }
            SurfaceEffect::MoveDir {
                move_id,
                src_handle,
                src_rel,
                dest_handle,
                dest_name,
                on_progress,
                on_done,
            } => {
                moves += 1;
                ensure!(
                    moves <= MAX_MOVES,
                    "effect: more than {MAX_MOVES} moveDir effects"
                );
                for (k, v) in [
                    ("moveId", move_id),
                    ("srcHandle", src_handle),
                    ("destHandle", dest_handle),
                    ("onDone", on_done),
                ] {
                    id_ok(k, v)?;
                }
                if let Some(p) = on_progress {
                    id_ok("onProgress", p)?;
                }
                if src_rel.contains("..")
                    || dest_name.contains("..")
                    || dest_name.contains('/')
                    || dest_name.contains('\\')
                {
                    bail!("effect: moveDir paths must stay relative without traversal");
                }
                sanitize_clean_text("moveDir.srcRel", src_rel, 1024, false)?;
                ensure!(
                    !dest_name.trim().is_empty(),
                    "effect: moveDir.destName is empty"
                );
                sanitize_clean_text("moveDir.destName", dest_name, 1024, false)?;
            }
        }
    }
    Ok(())
}
