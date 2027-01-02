//! Declarative side effects returned by `ui.surface` turns and their strict
//! host-side validation caps and gesture rules.

use std::collections::BTreeMap;

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use super::{SurfaceTone, sanitize_clean_text};

/// Maximum effects requested in a single surface frame.
pub const MAX_EFFECTS: usize = 32;
/// Maximum `schedule` effects in a single surface frame.
pub const MAX_SCHEDULES: usize = 8;
/// Maximum `startJob` effects in a single surface frame.
pub const MAX_JOBS: usize = 8;
/// Maximum `moveDir` effects in a single surface frame.
pub const MAX_MOVES: usize = 8;
/// Minimum delay for a `schedule` effect (100 ms).
pub const MIN_SCHEDULE_MS: u64 = 100;
/// Maximum delay for a `schedule` effect (1 hour).
pub const MAX_SCHEDULE_MS: u64 = 3_600_000;
/// Maximum characters in a toast message.
pub const MAX_TOAST_CHARS: usize = 500;
/// Maximum characters in a navigation route.
pub const MAX_ROUTE_CHARS: usize = 256;
/// Maximum JSON byte size for effect `args` (64 KiB).
pub const MAX_EFFECT_ARGS_BYTES: usize = 64 * 1024;
/// Maximum byte size for `http` effect body (256 KiB).
pub const MAX_EFFECT_BODY_BYTES: usize = 256 * 1024;
/// Maximum headers on an `http` effect.
pub const MAX_EFFECT_HEADERS: usize = 16;

const MAX_URL_CHARS: usize = 2048;
const MAX_MOVE_PATH_CHARS: usize = 1024;

/// Declarative side-effect executed by the host outside the GPUI UI thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "camelCase")]
pub enum SurfaceEffect {
    Http {
        #[serde(rename = "requestId", alias = "request_id")]
        request_id: String,
        method: String,
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        local: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        redirect: Option<String>,
    },
    PickFolder {
        #[serde(rename = "pickId", alias = "pick_id")]
        pick_id: String,
        #[serde(rename = "onResult", alias = "on_result")]
        on_result: String,
    },
    PickFile {
        #[serde(rename = "pickId", alias = "pick_id")]
        pick_id: String,
        #[serde(default)]
        filters: Vec<String>,
        #[serde(rename = "onResult", alias = "on_result")]
        on_result: String,
    },
    Schedule {
        #[serde(rename = "delayMs", alias = "delay_ms")]
        delay_ms: u64,
        action: String,
    },
    StartJob {
        #[serde(rename = "jobId", alias = "job_id")]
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
        #[serde(rename = "gameKey", alias = "game_key")]
        game_key: String,
    },
    OpenCovers {
        #[serde(rename = "gameKey", alias = "game_key")]
        game_key: String,
    },
    OpenGameSettings {
        #[serde(rename = "gameKey", alias = "game_key")]
        game_key: String,
    },
    OpenSurface {
        surface: String,
        #[serde(default)]
        args: Value,
    },
    AuthWebSignIn {
        #[serde(rename = "loginId", alias = "login_id")]
        login_id: String,
        #[serde(rename = "onComplete", alias = "on_complete")]
        on_complete: String,
    },
    MoveDir {
        #[serde(rename = "moveId", alias = "move_id")]
        move_id: String,
        #[serde(rename = "srcHandle", alias = "src_handle")]
        src_handle: String,
        #[serde(rename = "srcRel", alias = "src_rel")]
        src_rel: String,
        #[serde(rename = "destHandle", alias = "dest_handle")]
        dest_handle: String,
        #[serde(rename = "destName", alias = "dest_name")]
        dest_name: String,
        #[serde(
            default,
            rename = "onProgress",
            alias = "on_progress",
            skip_serializing_if = "Option::is_none"
        )]
        on_progress: Option<String>,
        #[serde(rename = "onDone", alias = "on_done")]
        on_done: String,
    },
}

impl SurfaceEffect {
    /// Whether the host may execute this effect only during a turn initiated
    /// by a direct user gesture (click/keypress), never from a timer or job.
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

fn check_ident(what: &str, v: &str) -> Result<()> {
    ensure!(
        !v.is_empty()
            && v.len() <= 128
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':')),
        "effect: {what} is not a valid identifier"
    );
    Ok(())
}

fn check_json_size(what: &str, v: &Value, max: usize) -> Result<()> {
    let bytes = serde_json::to_vec(v)?;
    ensure!(bytes.len() <= max, "effect: {what} exceeds {max} bytes");
    Ok(())
}

fn validate_http_effect(
    request_id: &str,
    method: &str,
    url: &str,
    headers: &BTreeMap<String, String>,
    body: Option<&str>,
    local: bool,
    redirect: Option<&str>,
) -> Result<()> {
    check_ident("requestId", request_id)?;
    if let Some(mode) = redirect {
        ensure!(
            matches!(mode, "follow" | "manual"),
            "effect: http redirect must be `follow` or `manual`"
        );
    }
    ensure!(
        matches!(method, "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD"),
        "effect: unsupported HTTP method `{method}`"
    );
    ensure!(
        url.chars().count() <= MAX_URL_CHARS
            && !url.chars().any(|c| c.is_control() || c.is_whitespace()),
        "effect: invalid HTTP URL"
    );
    let parsed = Url::parse(url).map_err(|e| anyhow::anyhow!("effect: invalid HTTP URL: {e}"))?;
    let scheme_ok = parsed.scheme() == "https" || (local && parsed.scheme() == "http");
    ensure!(
        scheme_ok
            && parsed.host_str().is_some()
            && parsed.username().is_empty()
            && parsed.password().is_none(),
        "effect: HTTP URL requires an allowed scheme, host, and no credentials"
    );
    ensure!(
        headers.len() <= MAX_EFFECT_HEADERS,
        "effect: more than {MAX_EFFECT_HEADERS} HTTP headers"
    );
    for (k, v) in headers {
        let name_ok = !k.is_empty()
            && k.len() <= 64
            && k.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        ensure!(
            name_ok && v.len() <= 1024 && !v.chars().any(char::is_control),
            "effect: invalid HTTP header `{k}`"
        );
    }
    if let Some(b) = body {
        ensure!(
            b.len() <= MAX_EFFECT_BODY_BYTES,
            "effect: HTTP body exceeds {MAX_EFFECT_BODY_BYTES} bytes"
        );
    }
    Ok(())
}

/// Validate every effect returned by a single surface frame.
pub fn validate_effects(effects: &[SurfaceEffect]) -> Result<()> {
    ensure!(
        effects.len() <= MAX_EFFECTS,
        "effect: frame requests {} effects, exceeding limit of {MAX_EFFECTS}",
        effects.len()
    );
    let schedules = effects
        .iter()
        .filter(|e| matches!(e, SurfaceEffect::Schedule { .. }))
        .count();
    ensure!(
        schedules <= MAX_SCHEDULES,
        "effect: more than {MAX_SCHEDULES} schedules in one frame"
    );
    let jobs = effects
        .iter()
        .filter(|e| matches!(e, SurfaceEffect::StartJob { .. }))
        .count();
    ensure!(
        jobs <= MAX_JOBS,
        "effect: more than {MAX_JOBS} jobs in one frame"
    );
    let moves = effects
        .iter()
        .filter(|e| matches!(e, SurfaceEffect::MoveDir { .. }))
        .count();
    ensure!(
        moves <= MAX_MOVES,
        "effect: more than {MAX_MOVES} moveDir effects in one frame"
    );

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
            } => validate_http_effect(
                request_id,
                method,
                url,
                headers,
                body.as_deref(),
                *local,
                redirect.as_deref(),
            )?,
            SurfaceEffect::PickFolder { pick_id, on_result } => {
                check_ident("pickId", pick_id)?;
                check_ident("onResult", on_result)?;
            }
            SurfaceEffect::PickFile {
                pick_id,
                filters,
                on_result,
            } => {
                check_ident("pickId", pick_id)?;
                check_ident("onResult", on_result)?;
                ensure!(
                    filters.len() <= 16
                        && filters.iter().all(|f| {
                            (1..=10).contains(&f.len())
                                && f.bytes().all(|b| b.is_ascii_alphanumeric())
                        }),
                    "effect: pickFile filters allow at most 16 alphanumeric extensions"
                );
            }
            SurfaceEffect::Schedule { delay_ms, action } => {
                check_ident("action", action)?;
                ensure!(
                    (MIN_SCHEDULE_MS..=MAX_SCHEDULE_MS).contains(delay_ms),
                    "effect: schedule delayMs must be within {MIN_SCHEDULE_MS}..={MAX_SCHEDULE_MS}"
                );
            }
            SurfaceEffect::StartJob {
                job_id,
                handler,
                args,
            } => {
                check_ident("jobId", job_id)?;
                check_ident("handler", handler)?;
                check_json_size("startJob.args", args, MAX_EFFECT_ARGS_BYTES)?;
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
                check_ident("surface", surface)?;
                check_json_size("openSurface.args", args, MAX_EFFECT_ARGS_BYTES)?;
            }
            SurfaceEffect::AuthWebSignIn {
                login_id,
                on_complete,
            } => {
                check_ident("loginId", login_id)?;
                check_ident("onComplete", on_complete)?;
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
                check_ident("moveId", move_id)?;
                check_ident("srcHandle", src_handle)?;
                check_ident("destHandle", dest_handle)?;
                check_ident("onDone", on_done)?;
                if let Some(p) = on_progress {
                    check_ident("onProgress", p)?;
                }
                if src_rel.contains("..")
                    || dest_name.contains("..")
                    || dest_name.contains('/')
                    || dest_name.contains('\\')
                {
                    bail!("effect: moveDir paths must stay relative without traversal");
                }
                sanitize_clean_text("moveDir.srcRel", src_rel, MAX_MOVE_PATH_CHARS, false)?;
                ensure!(
                    !dest_name.trim().is_empty(),
                    "effect: moveDir.destName is empty"
                );
                sanitize_clean_text("moveDir.destName", dest_name, MAX_MOVE_PATH_CHARS, false)?;
            }
        }
    }
    Ok(())
}
