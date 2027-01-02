//! Headless policy, privacy, and zero-cost evaluation helpers for extension
//! desktop/Big Screen hooks:
//! - `contributes.game_fields` (up to 8 fields, zero JS during layout)
//! - `ui.{view,set_view,run_action,info}` privacy & safety rules
//! - `contributes.replaces` (routes, workflows with fallback, game panels)
//! - `contributes.hide` with protected native surfaces and 1-click recovery
//! - `contributes.moments` zero-cost preflight (`boot` / `bigpicture_enter`)

use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, bail, ensure};
use irori_extensions::ui_slot::surface::sanitize_clean_text;
use serde_json::{Map, Value};

pub const MAX_GAME_FIELDS: usize = 8;
pub const MAX_SET_VIEW_SEARCH_CHARS: usize = 256;

/// Protected native UI surfaces that `contributes.hide` may never hide.
pub const PROTECTED_HIDE_TARGETS: &[&str] = &[
    "library",
    "nav.library",
    "settings",
    "nav.settings",
    "addons",
    "nav.addons",
    "search",
    "library.search",
    "window_controls",
    "titlebar.window_controls",
];

/// Native routes eligible for authorized `contributes.replaces`.
pub const REPLACEABLE_ROUTES: &[&str] = &["downloads", "stats", "wine", "emulators"];

/// Library workflows eligible for authorized `contributes.replaces` (auto-fallback on
/// `{ handled: false }`, error, or timeout).
pub const REPLACEABLE_WORKFLOWS: &[&str] = &[
    "library.add",
    "library.scanFolder",
    "library.categories",
    "library.statuses",
    "library.fields",
];

/// Game page panels eligible for authorized `contributes.replaces`.
pub const REPLACEABLE_GAME_PANELS: &[&str] =
    &["game.overview", "game.details", "game.related", "game.hltb"];

/// Game-specific actions that `ui.run_action` / `app.run_action` must reject.
const REJECTED_GAME_ACTIONS: &[&str] = &[
    "game.play",
    "game.launch",
    "game.stop",
    "game.install",
    "game.uninstall",
    "game.open_settings",
    "game.open_metadata_editor",
    "game.open_covers",
    "game.fetch_metadata",
    "game.hide",
    "game.favourite",
    "game.remove",
];

/// Declarative `contributes.game_fields` entry resolved purely from published data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GameFieldSpec {
    pub ext_id: String,
    pub id: String,
    pub label: String,
    pub data_key: String,
    pub surface: String,
    pub format: Option<String>,
    pub tone: Option<String>,
    pub tooltip_from: Option<String>,
    pub command: Option<String>,
}

/// Pure resolved game field rendered in `quick_facts` or `details` with zero JS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedGameField {
    pub ext_id: String,
    pub id: String,
    pub label: String,
    pub value: String,
    pub tooltip: Option<String>,
    pub tone: Option<String>,
    pub command: Option<String>,
}

/// Format a positive or negative integer with ASCII thousand grouping (`12,345`).
fn format_grouped_i64(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    for (idx, ch) in digits.chars().enumerate() {
        let rem = digits.len() - idx;
        if idx > 0 && rem.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Resolve up to [`MAX_GAME_FIELDS`] game fields directly from `ext_data` without
/// ever waking a JS worker during layout.
pub(crate) fn resolve_game_fields(
    specs: &[GameFieldSpec],
    ext_data: &BTreeMap<String, BTreeMap<String, Value>>,
    surface_filter: &str,
) -> Vec<ResolvedGameField> {
    let mut out = Vec::new();
    for spec in specs {
        if out.len() >= MAX_GAME_FIELDS {
            break;
        }
        if spec.surface != surface_filter && spec.surface != "both" {
            continue;
        }
        let Some(val) = ext_data
            .get(&spec.ext_id)
            .and_then(|m| m.get(&spec.data_key))
        else {
            continue;
        };
        let rendered = match val {
            Value::Null | Value::Array(_) | Value::Object(_) => continue,
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => {
                if spec.format.as_deref() == Some("grouped")
                    && let Some(i) = n.as_i64()
                {
                    format_grouped_i64(i)
                } else {
                    n.to_string()
                }
            }
            Value::String(s) => {
                let Ok(clean) = sanitize_clean_text("game_field", s, 120, false) else {
                    continue;
                };
                if clean.trim().is_empty() {
                    continue;
                }
                clean
            }
        };
        let tooltip = spec.tooltip_from.as_deref().and_then(|tk| {
            ext_data
                .get(&spec.ext_id)
                .and_then(|m| m.get(tk))
                .and_then(Value::as_str)
                .and_then(|s| sanitize_clean_text("game_field.tooltip", s, 240, false).ok())
        });
        out.push(ResolvedGameField {
            ext_id: spec.ext_id.clone(),
            id: spec.id.clone(),
            label: spec.label.clone(),
            value: rendered,
            tooltip,
            tone: spec.tone.clone(),
            command: spec.command.clone(),
        });
    }
    out
}

/// Zero-JS layout renderer for `contributes.game_fields` mounted in the Game Page
/// `details` or `quick_facts` surfaces. Returns an empty `Vec` with zero
/// allocations/worker spawns when no extension has published fields for `game_id`.
pub(super) fn render_game_field_rows(
    game_id: &irori_core::GameId,
    surface: &str,
    cx: &gpui_kit::App,
) -> Vec<gpui_kit::AnyElement> {
    let Some(reg) = cx.try_global::<GameFieldsGlobal>() else {
        return Vec::new();
    };
    if reg.specs.is_empty() {
        return Vec::new();
    }
    let key = game_id.key();
    let Some(ext_data) = reg.game_data.get(&key) else {
        return Vec::new();
    };
    let resolved = resolve_game_fields(&reg.specs, ext_data, surface);
    let muted = irori_ui::theme::UiColors::of(cx).muted;
    resolved
        .into_iter()
        .map(|f| {
            use gpui_kit::{ParentElement as _, Styled as _, div};
            irori_ui::components::overview::detail_row(
                f.label,
                div().text_sm().min_w_0().truncate().child(f.value),
                muted,
            )
        })
        .collect()
}

/// Global cache holding active `contributes.game_fields` declarations and
/// published per-game data snapshots (populated off-thread by `PublishedDataStore`).
#[derive(Default, Clone)]
pub(crate) struct GameFieldsGlobal {
    pub specs: Vec<GameFieldSpec>,
    pub game_data: BTreeMap<String, BTreeMap<String, BTreeMap<String, Value>>>,
}

impl gpui_kit::Global for GameFieldsGlobal {}

/// Sanitize the current library view snapshot returned to `ext_id` by `ui.view`.
///
/// Privacy invariants:
/// - Never expose `search` text, `showHidden`, or custom column names.
/// - Never expose another extension's active sort/filter ID (`sort: null` when
///   an extension sort owned by a different extension is active).
pub(crate) fn sanitize_view_for_ext(
    caller_ext_id: &str,
    view_mode: &str,
    active_sort: Option<&str>,
    active_sort_owner: Option<&str>,
    active_filter: Option<&str>,
    active_filter_owner: Option<&str>,
    selected_count: usize,
) -> Value {
    let exposed_sort = match (active_sort, active_sort_owner) {
        (Some(s), None) => Value::String(s.to_owned()),
        (Some(s), Some(owner)) if owner == caller_ext_id => Value::String(s.to_owned()),
        _ => Value::Null,
    };
    let exposed_filter = match (active_filter, active_filter_owner) {
        (Some(f), None) => Value::String(f.to_owned()),
        (Some(f), Some(owner)) if owner == caller_ext_id => Value::String(f.to_owned()),
        _ => Value::Null,
    };
    serde_json::json!({
        "mode": view_mode,
        "sort": exposed_sort,
        "filter": exposed_filter,
        "selectedCount": selected_count,
    })
}

/// Validate a `ui.set_view` / `app.set_view` mutation request.
/// `search` is write-only (`<= 256` chars, no control/bidi characters).
pub(crate) fn validate_set_view(req: &Map<String, Value>) -> Result<()> {
    if let Some(search) = req.get("search") {
        let s = search
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("set_view.search must be a string"))?;
        sanitize_clean_text("set_view.search", s, MAX_SET_VIEW_SEARCH_CHARS, false)?;
    }
    if req.contains_key("showHidden") || req.contains_key("show_hidden") {
        bail!("set_view cannot toggle showHidden");
    }
    Ok(())
}

/// Validate a `ui.run_action` / `app.run_action` target (rejecting game-specific actions).
pub(crate) fn validate_run_action(action_id: &str) -> Result<()> {
    let trimmed = action_id.trim();
    ensure!(
        !trimmed.is_empty(),
        "run_action requires a non-empty action id"
    );
    if trimmed.starts_with("game.") || REJECTED_GAME_ACTIONS.contains(&trimmed) {
        bail!("run_action rejects game-specific action `{trimmed}`");
    }
    Ok(())
}

/// Sanitized host metadata snapshot passed to [`build_sanitized_app_info`].
pub(crate) struct AppInfoSnapshot<'a> {
    pub version: &'a str,
    pub language: &'a str,
    pub mode: &'a str,
    pub scheme: &'a str,
    pub os: &'a str,
    pub active_route: &'a str,
    pub active_ext_route_owner: Option<&'a str>,
}

/// Build the privacy-safe `app.info` payload for `caller_ext_id`.
/// Masks other extensions' active routes as `"extension"` and never leaks host/user names.
pub(crate) fn build_sanitized_app_info(caller_ext_id: &str, snap: &AppInfoSnapshot<'_>) -> Value {
    let safe_route = match snap.active_ext_route_owner {
        Some(owner) if owner != caller_ext_id => "extension",
        _ => snap.active_route,
    };
    serde_json::json!({
        "version": snap.version,
        "language": snap.language,
        "mode": snap.mode,
        "scheme": snap.scheme,
        "os": snap.os,
        "route": safe_route,
    })
}

/// Check whether `target` may be hidden by `contributes.hide`.
/// Returns `false` for protected native surfaces or targets explicitly recovered by the user.
pub(crate) fn may_hide_surface(target: &str, user_recovered: &HashSet<String>) -> bool {
    let norm = target.trim().to_ascii_lowercase();
    if norm.is_empty() || PROTECTED_HIDE_TARGETS.contains(&norm.as_str()) {
        return false;
    }
    !user_recovered.contains(&norm)
}

/// Check whether `target` is an authorized replacement target in `replaces`.
pub(crate) fn is_authorized_replacement(target: &str) -> bool {
    REPLACEABLE_ROUTES.contains(&target)
        || REPLACEABLE_WORKFLOWS.contains(&target)
        || REPLACEABLE_GAME_PANELS.contains(&target)
}

/// Zero-cost `contributes.moments` preflight entry evaluated purely from manifest
/// + install state + `settings.json` BEFORE spawning any `irori-ext-host` worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MomentCandidate {
    pub ext_id: String,
    pub on: String,
    pub surface: String,
    pub modes: Vec<String>,
    pub when_setting: Option<String>,
}

/// Evaluate which moment extensions should wake for `(trigger, current_mode)`.
/// Returns empty (0 workers) when `safe_mode` is active, when no extension is enabled,
/// or when `when_setting` evaluates falsy in `ext_settings`.
pub(crate) fn preflight_moments(
    candidates: &[MomentCandidate],
    enabled_extensions: &HashSet<String>,
    ext_settings: &BTreeMap<String, BTreeMap<String, Value>>,
    trigger: &str,
    current_mode: &str,
    safe_mode: bool,
) -> Vec<MomentCandidate> {
    if safe_mode || enabled_extensions.is_empty() {
        return Vec::new();
    }
    candidates
        .iter()
        .filter(|m| {
            if !enabled_extensions.contains(&m.ext_id) || m.on != trigger {
                return false;
            }
            if !m.modes.is_empty() && !m.modes.iter().any(|md| md == current_mode) {
                return false;
            }
            match &m.when_setting {
                None => true,
                Some(key) => ext_settings
                    .get(&m.ext_id)
                    .and_then(|s| s.get(key))
                    .is_some_and(|v| match v {
                        Value::Bool(b) => *b,
                        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
                        Value::String(s) => !s.is_empty(),
                        _ => false,
                    }),
            }
        })
        .cloned()
        .collect()
}

pub(crate) fn handle_desk_policy(
    ext_id: &str,
    op: &str,
    payload: &Value,
    cx: &gpui_kit::App,
) -> Result<Value> {
    match op {
        "ui.view" => Ok(sanitize_view_for_ext(
            ext_id,
            payload
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("grid"),
            payload.get("sort").and_then(Value::as_str),
            payload.get("sortOwner").and_then(Value::as_str),
            payload.get("filter").and_then(Value::as_str),
            payload.get("filterOwner").and_then(Value::as_str),
            payload
                .get("selectedCount")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize,
        )),
        "ui.set_view" => {
            let map = payload
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("set_view requires an object"))?;
            validate_set_view(map)?;
            Ok(Value::Bool(true))
        }
        "ui.run_action" => {
            validate_run_action(payload.get("action").and_then(Value::as_str).unwrap_or(""))?;
            Ok(Value::Bool(true))
        }
        "app.info" => {
            let lang = irori_ui::i18n::language();
            let snap = AppInfoSnapshot {
                version: env!("CARGO_PKG_VERSION"),
                language: &lang,
                mode: payload
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("desktop"),
                scheme: payload
                    .get("scheme")
                    .and_then(Value::as_str)
                    .unwrap_or("dark"),
                os: irori_extensions::current_os_name(),
                active_route: payload
                    .get("route")
                    .and_then(Value::as_str)
                    .unwrap_or("library"),
                active_ext_route_owner: payload.get("routeOwner").and_then(Value::as_str),
            };
            Ok(build_sanitized_app_info(ext_id, &snap))
        }
        "hide.check" => {
            let target = payload.get("target").and_then(Value::as_str).unwrap_or("");
            Ok(Value::Bool(may_hide_surface(target, &HashSet::new())))
        }
        "replace.check" => {
            let target = payload.get("target").and_then(Value::as_str).unwrap_or("");
            Ok(Value::Bool(is_authorized_replacement(target)))
        }
        "moments.preflight" => {
            let safe = irori_ui::backend(cx).ext_host.is_suppressed();
            let enabled: HashSet<String> = irori_ui::backend(cx)
                .settings
                .app()
                .enabled_extensions
                .iter()
                .cloned()
                .collect();
            let cand = MomentCandidate {
                ext_id: ext_id.to_owned(),
                on: payload
                    .get("on")
                    .and_then(Value::as_str)
                    .unwrap_or("boot")
                    .to_owned(),
                surface: payload
                    .get("surface")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                modes: Vec::new(),
                when_setting: payload
                    .get("whenSetting")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            };
            let ok =
                !preflight_moments(&[cand], &enabled, &BTreeMap::new(), "boot", "desktop", safe)
                    .is_empty();
            Ok(Value::Bool(ok))
        }
        _ => Ok(Value::Null),
    }
}

#[cfg(test)]
#[path = "desk_policy_tests.rs"]
mod tests;
