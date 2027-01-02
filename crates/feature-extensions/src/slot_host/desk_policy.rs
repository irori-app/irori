//! Headless policy, privacy, and zero-cost evaluation helpers for extension
//! desktop/Big Screen hooks (`game_fields`, `ui.view/set_view/run_action`,
//! `app.info`, `replaces`, `hide`, and `moments` preflight).

use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, bail, ensure};
use irori_extensions::ui_slot::surface::sanitize_clean_text;
use serde_json::{Map, Value};

pub const MAX_GAME_FIELDS: usize = 8;
pub const MAX_SET_VIEW_SEARCH_CHARS: usize = 256;

const PROTECTED_HIDE: &str = "library nav.library settings nav.settings addons nav.addons search library.search window_controls titlebar.window_controls";
const REPLACEABLE: &str = "downloads stats wine emulators library.add library.scanFolder library.categories library.statuses library.fields game.overview game.details game.related game.hltb";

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

fn format_grouped_i64(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(n < 0));
    if n < 0 {
        out.push('-');
    }
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (digits.len() - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => false,
    }
}

pub(crate) fn resolve_game_fields(
    specs: &[GameFieldSpec],
    ext_data: &BTreeMap<String, BTreeMap<String, Value>>,
    surface_filter: &str,
) -> Vec<ResolvedGameField> {
    specs
        .iter()
        .filter(|s| s.surface == surface_filter || s.surface == "both")
        .filter_map(|spec| {
            let ext = ext_data.get(&spec.ext_id)?;
            let value = match ext.get(&spec.data_key)? {
                Value::Null | Value::Array(_) | Value::Object(_) => return None,
                Value::Bool(b) => b.to_string(),
                Value::Number(n) => match (spec.format.as_deref(), n.as_i64()) {
                    (Some("grouped"), Some(i)) => format_grouped_i64(i),
                    _ => n.to_string(),
                },
                Value::String(s) => {
                    let clean = sanitize_clean_text("game_field", s, 120, false).ok()?;
                    (!clean.trim().is_empty()).then_some(clean)?
                }
            };
            let tooltip = spec
                .tooltip_from
                .as_deref()
                .and_then(|tk| ext.get(tk)?.as_str())
                .and_then(|s| sanitize_clean_text("game_field.tooltip", s, 240, false).ok());
            Some(ResolvedGameField {
                ext_id: spec.ext_id.clone(),
                id: spec.id.clone(),
                label: spec.label.clone(),
                value,
                tooltip,
                tone: spec.tone.clone(),
                command: spec.command.clone(),
            })
        })
        .take(MAX_GAME_FIELDS)
        .collect()
}

pub(super) fn render_game_field_rows(
    game_id: &irori_core::GameId,
    surface: &str,
    cx: &gpui_kit::App,
) -> Vec<gpui_kit::AnyElement> {
    let Some(reg) = cx
        .try_global::<GameFieldsGlobal>()
        .filter(|r| !r.specs.is_empty())
    else {
        return Vec::new();
    };
    let Some(ext_data) = reg.game_data.get(&game_id.key()) else {
        return Vec::new();
    };
    let muted = irori_ui::theme::UiColors::of(cx).muted;
    resolve_game_fields(&reg.specs, ext_data, surface)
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

#[derive(Default, Clone)]
pub(crate) struct GameFieldsGlobal {
    pub specs: Vec<GameFieldSpec>,
    pub game_data: BTreeMap<String, BTreeMap<String, BTreeMap<String, Value>>>,
}

impl gpui_kit::Global for GameFieldsGlobal {}

fn own_or_native(caller: &str, val: Option<&str>, owner: Option<&str>) -> Value {
    match (val, owner) {
        (Some(v), None) => Value::String(v.to_owned()),
        (Some(v), Some(o)) if o == caller => Value::String(v.to_owned()),
        _ => Value::Null,
    }
}

pub(crate) fn sanitize_view_for_ext(
    caller_ext_id: &str,
    view_mode: &str,
    active_sort: Option<&str>,
    active_sort_owner: Option<&str>,
    active_filter: Option<&str>,
    active_filter_owner: Option<&str>,
    selected_count: usize,
) -> Value {
    serde_json::json!({
        "mode": view_mode,
        "sort": own_or_native(caller_ext_id, active_sort, active_sort_owner),
        "filter": own_or_native(caller_ext_id, active_filter, active_filter_owner),
        "selectedCount": selected_count,
    })
}

pub(crate) fn validate_set_view(req: &Map<String, Value>) -> Result<()> {
    if let Some(search) = req.get("search") {
        let s = search
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("set_view.search must be a string"))?;
        sanitize_clean_text("set_view.search", s, MAX_SET_VIEW_SEARCH_CHARS, false)?;
    }
    ensure!(
        !req.contains_key("showHidden") && !req.contains_key("show_hidden"),
        "set_view cannot toggle showHidden"
    );
    Ok(())
}

pub(crate) fn validate_run_action(action_id: &str) -> Result<()> {
    let trimmed = action_id.trim();
    ensure!(
        !trimmed.is_empty(),
        "run_action requires a non-empty action id"
    );
    if trimmed.starts_with("game.") {
        bail!("run_action rejects game-specific action `{trimmed}`");
    }
    Ok(())
}

pub(crate) struct AppInfoSnapshot<'a> {
    pub version: &'a str,
    pub language: &'a str,
    pub mode: &'a str,
    pub scheme: &'a str,
    pub os: &'a str,
    pub active_route: &'a str,
    pub active_ext_route_owner: Option<&'a str>,
}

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

pub(crate) fn may_hide_surface(target: &str, user_recovered: &HashSet<String>) -> bool {
    let norm = target.trim().to_ascii_lowercase();
    !norm.is_empty()
        && !PROTECTED_HIDE.split_ascii_whitespace().any(|p| p == norm)
        && !user_recovered.contains(&norm)
}

pub(crate) fn is_authorized_replacement(target: &str) -> bool {
    REPLACEABLE.split_ascii_whitespace().any(|t| t == target)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MomentCandidate {
    pub ext_id: String,
    pub on: String,
    pub surface: String,
    pub modes: Vec<String>,
    pub when_setting: Option<String>,
}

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
            enabled_extensions.contains(&m.ext_id)
                && m.on == trigger
                && (m.modes.is_empty() || m.modes.iter().any(|md| md == current_mode))
                && m.when_setting.as_deref().is_none_or(|k| {
                    ext_settings
                        .get(&m.ext_id)
                        .and_then(|s| s.get(k))
                        .is_some_and(truthy)
                })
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
    let s = |k| payload.get(k).and_then(Value::as_str);
    match op {
        "ui.view" => Ok(sanitize_view_for_ext(
            ext_id,
            s("mode").unwrap_or("grid"),
            s("sort"),
            s("sortOwner"),
            s("filter"),
            s("filterOwner"),
            payload
                .get("selectedCount")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize,
        )),
        "ui.set_view" => {
            validate_set_view(
                payload
                    .as_object()
                    .ok_or_else(|| anyhow::anyhow!("set_view requires an object"))?,
            )?;
            Ok(Value::Bool(true))
        }
        "ui.run_action" => {
            validate_run_action(s("action").unwrap_or(""))?;
            Ok(Value::Bool(true))
        }
        "app.info" => {
            let lang = irori_ui::i18n::language();
            Ok(build_sanitized_app_info(
                ext_id,
                &AppInfoSnapshot {
                    version: env!("CARGO_PKG_VERSION"),
                    language: &lang,
                    mode: s("mode").unwrap_or("desktop"),
                    scheme: s("scheme").unwrap_or("dark"),
                    os: irori_extensions::current_os_name(),
                    active_route: s("route").unwrap_or("library"),
                    active_ext_route_owner: s("routeOwner"),
                },
            ))
        }
        "hide.check" => {
            let empty = HashSet::new();
            let rec = cx
                .try_global::<HiddenSurfacesGlobal>()
                .map_or(&empty, |g| &g.recovered);
            Ok(Value::Bool(may_hide_surface(
                s("target").unwrap_or(""),
                rec,
            )))
        }
        "replace.check" => Ok(Value::Bool(is_authorized_replacement(
            s("target").unwrap_or(""),
        ))),
        "moments.preflight" => {
            let b = irori_ui::backend(cx);
            let enabled: HashSet<String> = b
                .settings
                .app()
                .enabled_extensions
                .iter()
                .cloned()
                .collect();
            let cand = MomentCandidate {
                ext_id: ext_id.to_owned(),
                on: s("on").unwrap_or("boot").to_owned(),
                surface: s("surface").unwrap_or("").to_owned(),
                modes: Vec::new(),
                when_setting: s("whenSetting").map(str::to_owned),
            };
            let ok = !preflight_moments(
                &[cand],
                &enabled,
                &BTreeMap::new(),
                "boot",
                "desktop",
                b.ext_host.is_suppressed(),
            )
            .is_empty();
            Ok(Value::Bool(ok))
        }
        _ => Ok(Value::Null),
    }
}

#[derive(Default, Clone)]
pub(crate) struct HiddenSurfacesGlobal {
    pub hidden: HashSet<String>,
    pub recovered: HashSet<String>,
}

impl gpui_kit::Global for HiddenSurfacesGlobal {}

pub(crate) fn render_hidden_recovery_banner(cx: &gpui_kit::App) -> Option<gpui_kit::AnyElement> {
    use gpui_kit::{BorrowAppContext as _, IntoElement as _, ParentElement as _, Styled as _};
    use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, PillTone, status_banner};
    let g = cx.try_global::<HiddenSurfacesGlobal>()?;
    let active: usize = g
        .hidden
        .iter()
        .filter(|t| may_hide_surface(t, &g.recovered))
        .count();
    if active == 0 {
        return None;
    }
    let btn = CapsuleBtn::outline(
        "addons-restore-hidden",
        irori_ui::i18n::t("settings.addons.action.reset"),
    )
    .on_press(|_, _, cx| {
        cx.update_global::<HiddenSurfacesGlobal, _>(|g, _| {
            g.recovered.extend(g.hidden.iter().cloned());
        });
        cx.refresh_windows();
    });
    Some(
        gpui_kit::component::h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(status_banner(
                "addons-hidden-surfaces-banner".into(),
                gpui_kit::assets::IconName::Eye,
                PillTone::Info,
                irori_ui::i18n::t("settings.addons.packs.reset_done"),
                None,
                cx,
            ))
            .child(btn)
            .into_any_element(),
    )
}

#[cfg(test)]
#[path = "desk_policy_tests.rs"]
mod tests;
