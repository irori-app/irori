//! Declarative side effects returned by `ui.surface` turns and their strict
//! host-side validation caps and gesture rules.

use std::collections::BTreeMap;

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use super::{SurfaceTone, check_filters, id_ok, sanitize_clean_text};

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

camel_struct! {
    HttpEffect { request_id: String, method: String, url: String, headers: BTreeMap<String, String>, body: Option<String>, local: bool, redirect: Option<String> }
    MoveDirEffect { move_id: String, src_handle: String, src_rel: String, dest_handle: String, dest_name: String, on_progress: Option<String>, on_done: String }
}

/// Declarative side-effect executed by the host outside the GPUI UI thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "effect",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SurfaceEffect {
    Http(HttpEffect),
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
    MoveDir(MoveDirEffect),
}

impl SurfaceEffect {
    pub const fn needs_gesture(&self) -> bool {
        matches!(
            self,
            Self::MoveDir(_)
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

fn json_ok(what: &str, v: &Value, max: usize) -> Result<()> {
    ensure!(
        serde_json::to_vec(v)?.len() <= max,
        "effect: {what} exceeds {max} bytes"
    );
    Ok(())
}
fn non_empty_clean(what: &str, s: &str, max: usize) -> Result<()> {
    ensure!(!s.trim().is_empty(), "effect: {what} is empty");
    sanitize_clean_text(what, s, max, false).map(|_| ())
}

fn check_http(h: &HttpEffect) -> Result<()> {
    id_ok("requestId", &h.request_id)?;
    let parsed =
        Url::parse(&h.url).map_err(|e| anyhow::anyhow!("effect: invalid HTTP URL: {e}"))?;
    let scheme_ok = parsed.scheme() == "https" || (h.local && parsed.scheme() == "http");
    ensure!(
        h.redirect
            .as_deref()
            .is_none_or(|m| matches!(m, "follow" | "manual"))
            && matches!(
                h.method.as_str(),
                "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD"
            )
            && h.url.chars().count() <= 2048
            && !h.url.chars().any(|c| c.is_control() || c.is_whitespace())
            && scheme_ok
            && parsed.host_str().is_some()
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && h.headers.len() <= MAX_EFFECT_HEADERS
            && h.body
                .as_deref()
                .is_none_or(|b| b.len() <= MAX_EFFECT_BODY_BYTES),
        "effect: disallowed HTTP parameters"
    );
    for (k, v) in &h.headers {
        ensure!(
            (1..=64).contains(&k.len())
                && k.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                && v.len() <= 1024
                && !v.chars().any(char::is_control),
            "effect: invalid HTTP header `{k}`"
        );
    }
    Ok(())
}

pub(crate) fn validate_effects(effects: &[SurfaceEffect]) -> Result<()> {
    ensure!(
        effects.len() <= MAX_EFFECTS,
        "effect: frame exceeds limit of {MAX_EFFECTS}"
    );
    let (mut sched, mut jobs, mut moves) = (0usize, 0usize, 0usize);
    for effect in effects {
        match effect {
            SurfaceEffect::Http(h) => check_http(h)?,
            SurfaceEffect::PickFolder { pick_id, on_result }
            | SurfaceEffect::AuthWebSignIn {
                login_id: pick_id,
                on_complete: on_result,
            } => {
                id_ok("id", pick_id)?;
                id_ok("callback", on_result)?;
            }
            SurfaceEffect::PickFile {
                pick_id,
                filters,
                on_result,
            } => {
                id_ok("pickId", pick_id)?;
                id_ok("onResult", on_result)?;
                ensure!(check_filters(filters), "effect: invalid pickFile filters");
            }
            SurfaceEffect::Schedule { delay_ms, action } => {
                sched += 1;
                id_ok("action", action)?;
                ensure!(
                    sched <= MAX_SCHEDULES
                        && (MIN_SCHEDULE_MS..=MAX_SCHEDULE_MS).contains(delay_ms),
                    "effect: invalid schedule"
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
                non_empty_clean("toast.message", message, MAX_TOAST_CHARS)?
            }
            SurfaceEffect::Close => {}
            SurfaceEffect::Navigate { route } => {
                non_empty_clean("navigate.route", route, MAX_ROUTE_CHARS)?
            }
            SurfaceEffect::OpenMetadataEditor { game_key }
            | SurfaceEffect::OpenCovers { game_key }
            | SurfaceEffect::OpenGameSettings { game_key } => {
                non_empty_clean("gameKey", game_key, 256)?
            }
            SurfaceEffect::OpenSurface { surface, args } => {
                id_ok("surface", surface)?;
                json_ok("openSurface.args", args, MAX_EFFECT_ARGS_BYTES)?;
            }
            SurfaceEffect::MoveDir(m) => {
                moves += 1;
                ensure!(moves <= MAX_MOVES, "effect: more than {MAX_MOVES} moveDir");
                for (k, v) in [
                    ("moveId", &m.move_id),
                    ("srcHandle", &m.src_handle),
                    ("destHandle", &m.dest_handle),
                    ("onDone", &m.on_done),
                ] {
                    id_ok(k, v)?;
                }
                if let Some(p) = &m.on_progress {
                    id_ok("onProgress", p)?;
                }
                if m.src_rel.contains("..")
                    || m.dest_name.contains("..")
                    || m.dest_name.contains(['/', '\\'])
                {
                    bail!("effect: moveDir paths must stay relative without traversal");
                }
                sanitize_clean_text("moveDir.srcRel", &m.src_rel, 1024, false)?;
                non_empty_clean("moveDir.destName", &m.dest_name, 1024)?;
            }
        }
    }
    Ok(())
}
