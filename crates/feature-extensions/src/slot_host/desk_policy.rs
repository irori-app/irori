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
pub struct GameFieldSpec {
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
pub struct ResolvedGameField {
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
pub fn resolve_game_fields(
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
pub struct GameFieldsGlobal {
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
pub fn sanitize_view_for_ext(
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
pub fn validate_set_view(req: &Map<String, Value>) -> Result<()> {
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
pub fn validate_run_action(action_id: &str) -> Result<()> {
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
pub struct AppInfoSnapshot<'a> {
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
pub fn build_sanitized_app_info(caller_ext_id: &str, snap: &AppInfoSnapshot<'_>) -> Value {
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
pub fn may_hide_surface(target: &str, user_recovered: &HashSet<String>) -> bool {
    let norm = target.trim().to_ascii_lowercase();
    if norm.is_empty() || PROTECTED_HIDE_TARGETS.contains(&norm.as_str()) {
        return false;
    }
    !user_recovered.contains(&norm)
}

/// Check whether `target` is an authorized replacement target in `replaces`.
pub fn is_authorized_replacement(target: &str) -> bool {
    REPLACEABLE_ROUTES.contains(&target)
        || REPLACEABLE_WORKFLOWS.contains(&target)
        || REPLACEABLE_GAME_PANELS.contains(&target)
}

/// Zero-cost `contributes.moments` preflight entry evaluated purely from manifest
/// + install state + `settings.json` BEFORE spawning any `irori-ext-host` worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MomentCandidate {
    pub ext_id: String,
    pub on: String,
    pub surface: String,
    pub modes: Vec<String>,
    pub when_setting: Option<String>,
}

/// Evaluate which moment extensions should wake for `(trigger, current_mode)`.
/// Returns empty (0 workers) when `safe_mode` is active, when no extension is enabled,
/// or when `when_setting` evaluates falsy in `ext_settings`.
pub fn preflight_moments(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_game_fields_without_js_and_caps_at_eight() {
        let mut data = BTreeMap::new();
        let mut ext = BTreeMap::new();
        ext.insert("points".into(), serde_json::json!(12345));
        ext.insert("tip".into(), serde_json::json!("Mastery progress"));
        data.insert("community.ra".into(), ext);
        let specs: Vec<_> = (0..10)
            .map(|i| GameFieldSpec {
                ext_id: "community.ra".into(),
                id: format!("f{i}"),
                label: format!("Field {i}"),
                data_key: "points".into(),
                surface: "quick_facts".into(),
                format: Some("grouped".into()),
                tone: None,
                tooltip_from: Some("tip".into()),
                command: None,
            })
            .collect();
        let resolved = resolve_game_fields(&specs, &data, "quick_facts");
        assert_eq!(resolved.len(), MAX_GAME_FIELDS);
        assert_eq!(resolved[0].value, "12,345");
        assert_eq!(resolved[0].tooltip.as_deref(), Some("Mastery progress"));
    }

    #[test]
    fn view_and_info_privacy_hide_other_exts_and_search_text() {
        let v = sanitize_view_for_ext(
            "community.a",
            "grid",
            Some("ext-sort"),
            Some("community.b"),
            Some("ext-filter"),
            Some("community.a"),
            2,
        );
        assert_eq!(v["sort"], Value::Null);
        assert_eq!(v["filter"], Value::String("ext-filter".into()));
        assert!(v.get("search").is_none());
        assert!(v.get("showHidden").is_none());

        let info = build_sanitized_app_info(
            "community.a",
            &AppInfoSnapshot {
                version: "1.7.1",
                language: "en",
                mode: "desktop",
                scheme: "dark",
                os: "linux",
                active_route: "ext:community.b:dash",
                active_ext_route_owner: Some("community.b"),
            },
        );
        assert_eq!(info["route"], Value::String("extension".into()));
        assert!(validate_run_action("game.play").is_err());
        assert!(validate_run_action("library.refresh").is_ok());
    }

    #[test]
    fn hide_policy_protects_core_surfaces_and_moments_preflight_is_zero_cost() {
        let recovered = HashSet::new();
        assert!(!may_hide_surface("library", &recovered));
        assert!(!may_hide_surface("settings", &recovered));
        assert!(!may_hide_surface("addons", &recovered));
        assert!(may_hide_surface("stats", &recovered));

        let cand = MomentCandidate {
            ext_id: "community.boot".into(),
            on: "boot".into(),
            surface: "overlay".into(),
            modes: vec!["desktop".into()],
            when_setting: Some("show_intro".into()),
        };
        let enabled = HashSet::from(["community.boot".to_owned()]);
        let settings = BTreeMap::new();
        assert!(
            preflight_moments(
                std::slice::from_ref(&cand),
                &enabled,
                &settings,
                "boot",
                "desktop",
                false
            )
            .is_empty()
        );
        assert!(
            preflight_moments(
                std::slice::from_ref(&cand),
                &enabled,
                &settings,
                "boot",
                "desktop",
                true
            )
            .is_empty()
        );
        let mut settings_on = BTreeMap::new();
        settings_on.insert(
            "community.boot".into(),
            BTreeMap::from([("show_intro".into(), Value::Bool(true))]),
        );
        assert_eq!(
            preflight_moments(&[cand], &enabled, &settings_on, "boot", "desktop", false).len(),
            1
        );
    }
}
