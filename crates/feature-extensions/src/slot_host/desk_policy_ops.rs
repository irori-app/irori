//! Policy validation, route navigation, `handle_desk_policy`, and hidden-surface
//! recovery banner split from `desk_policy.rs` to stay under the 800-line ceiling.

use anyhow::{Result, bail, ensure};
use irori_core::Runner;
use irori_ui::nav;

use super::*;

const PROTECTED_HIDE: &str = "library nav.library settings nav.settings addons nav.addons search library.search window_controls titlebar.window_controls";
const REPLACEABLE: &str = "downloads stats wine emulators library.add library.scanFolder library.categories library.statuses library.fields game.overview game.details game.related game.hltb";

pub(crate) fn navigate_route(route: &str, cx: &mut App) {
    macro_rules! rmap { ($v:expr; $($k:literal => $r:expr),+ $(,)?) => { match $v { $($k => Some($r),)+ _ => None } }; }
    let s = route.trim();
    let r = rmap!(s;
        "library" => nav::Route::Library, "downloads" => nav::Route::Downloads, "stats" => nav::Route::Stats,
        "emulators" => nav::Route::Emulators, "wine" => nav::Route::WineManager, "stores" => nav::Route::Stores,
        "bigpicture" => nav::Route::BigPicture, "addons" => nav::Route::Settings("addons".into()),
    )
    .or_else(|| s.strip_prefix("settings").map(|rest| nav::Route::Settings(rest.strip_prefix('/').unwrap_or("general").to_owned().into())))
    .or_else(|| s.strip_prefix("game:")?.split_once(':').and_then(|(st, app)| Some(nav::Route::Game(GameId::new(Runner::from_id(st)?, app)))));
    if let Some(route) = r {
        nav::navigate(route, cx);
    }
}

fn own_or_native(caller: &str, val: Option<&str>, owner: Option<&str>) -> Value {
    match (val, owner) {
        (Some(v), None) => Value::String(v.to_owned()),
        (Some(v), Some(o)) if o == caller => Value::String(v.to_owned()),
        _ => Value::Null,
    }
}

pub(crate) fn sanitize_view_for_ext(
    caller: &str,
    mode: &str,
    sort: Option<&str>,
    sort_owner: Option<&str>,
    filter: Option<&str>,
    filter_owner: Option<&str>,
    selected_count: usize,
) -> Value {
    json!({
        "mode": mode, "sort": own_or_native(caller, sort, sort_owner),
        "filter": own_or_native(caller, filter, filter_owner), "selectedCount": selected_count,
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
    ensure!(!trimmed.is_empty(), "run_action requires action id");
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

pub(crate) fn build_sanitized_app_info(caller: &str, snap: &AppInfoSnapshot<'_>) -> Value {
    let route = match snap.active_ext_route_owner {
        Some(o) if o != caller => "extension",
        _ => snap.active_route,
    };
    json!({ "version": snap.version, "language": snap.language, "mode": snap.mode, "scheme": snap.scheme, "os": snap.os, "route": route })
}

pub(crate) fn may_hide_surface(target: &str, user_recovered: &HashSet<String>) -> bool {
    let norm = target.trim().to_ascii_lowercase();
    !norm.is_empty()
        && !PROTECTED_HIDE.split(' ').any(|p| p == norm)
        && !user_recovered.contains(&norm)
}

pub(crate) fn is_authorized_replacement(target: &str) -> bool {
    REPLACEABLE.split(' ').any(|t| t == target)
}

pub(crate) fn preflight_moments(
    candidates: &[MomentCandidate],
    enabled: &HashSet<String>,
    settings: &BTreeMap<String, BTreeMap<String, Value>>,
    trigger: &str,
    mode: &str,
    safe_mode: bool,
) -> Vec<MomentCandidate> {
    if safe_mode || enabled.is_empty() {
        return Vec::new();
    }
    candidates
        .iter()
        .filter(|m| {
            enabled.contains(&m.ext_id)
                && m.on == trigger
                && (m.modes.is_empty() || m.modes.iter().any(|md| md == mode))
                && m.when_setting.as_deref().is_none_or(|k| {
                    settings
                        .get(&m.ext_id)
                        .and_then(|s| s.get(k))
                        .is_some_and(is_truthy)
                })
        })
        .cloned()
        .collect()
}

pub(crate) fn handle_desk_policy(
    ext_id: &str,
    op: &str,
    payload: &Value,
    has_gesture: bool,
    cx: &mut App,
) -> Result<Value> {
    if matches!(
        op,
        "ui.set_view" | "ui.run_action" | "ui.navigate" | "layout.set_grid_policy"
    ) {
        ensure!(has_gesture, "{op} requires a live user gesture");
    }
    let s = |k| jstr(payload, k);
    let live = cx
        .try_global::<LiveDesktopState>()
        .cloned()
        .unwrap_or_default();
    let or_def = |v: &'static str, d: &'static str| if v.is_empty() { d } else { v };
    let or_def_s = |v: &str, d: &str| {
        if v.is_empty() {
            d.to_owned()
        } else {
            v.to_owned()
        }
    };
    macro_rules! dops { ($($k:literal => $e:expr),+ $(,)?) => { match op { $($k => $e,)+ _ => Ok(Value::Null) } }; }
    dops!(
        "ui.view" => Ok(sanitize_view_for_ext(ext_id, &or_def_s(&live.library_mode, "grid"), live.sort.as_deref(), live.sort_owner.as_deref(), live.filter.as_deref(), live.filter_owner.as_deref(), live.selected_count)),
        "ui.set_view" => {
            let obj = payload.as_object().ok_or_else(|| anyhow::anyhow!("set_view requires an object"))?;
            validate_set_view(obj)?;
            update_live_desktop_state(cx, |st| {
                if let Some(m) = s("mode") { st.library_mode = m.into(); }
                if let Some(so) = s("sort") { (st.sort, st.sort_owner) = (Some(so.into()), Some(ext_id.into())); }
                if let Some(fi) = s("filter") { (st.filter, st.filter_owner) = (Some(fi.into()), Some(ext_id.into())); }
                st.pending_view_patch = Some(obj.clone());
            });
            cx.refresh_windows();
            Ok(Value::Bool(true))
        },
        "ui.run_action" => {
            let act = s("action").unwrap_or("");
            validate_run_action(act)?;
            update_live_desktop_state(cx, |st| st.pending_action = Some(act.into()));
            cx.refresh_windows();
            Ok(Value::Bool(true))
        },
        "ui.navigate" => { navigate_route(s("route").unwrap_or(""), cx); Ok(Value::Bool(true)) },
        "ui.capabilities" => Ok(json!({ "surfaces": ["dialog", "wizard", "page", "sheet", "widget", "overlay"], "quickDialogs": ["confirm", "prompt", "choose", "copy", "notify", "open_surface"], "regions": ["toolbar", "footer", "header_actions", "bp_overlay", "game_fields"] })),
        "layout.set_grid_policy" => { update_live_desktop_state(cx, |st| st.grid_policy = Some(payload.clone())); cx.refresh_windows(); Ok(Value::Bool(true)) },
        "app.info" => {
            let (lang, route) = (i18n::language(), or_def_s(&live.active_route, "library"));
            Ok(build_sanitized_app_info(ext_id, &AppInfoSnapshot {
                version: env!("CARGO_PKG_VERSION"), language: &lang, mode: or_def(live.mode, "desktop"),
                scheme: or_def(live.scheme, "dark"), os: irori_extensions::current_os_name(),
                active_route: &route, active_ext_route_owner: live.active_ext_route_owner.as_deref(),
            }))
        },
        "hide.check" => Ok(Value::Bool(may_hide_surface(s("target").unwrap_or(""), cx.try_global::<ManifestContributesGlobal>().map_or(&HashSet::new(), |g| &g.recovered)))),
        "replace.check" => Ok(Value::Bool(is_authorized_replacement(s("target").unwrap_or("")))),
    )
}

pub(crate) fn render_hidden_recovery_banner(cx: &App) -> Option<gpui_kit::AnyElement> {
    use gpui_kit::IntoElement as _;
    use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, PillTone, status_banner};
    let g = cx.try_global::<ManifestContributesGlobal>()?;
    if !g.hidden.iter().any(|t| may_hide_surface(t, &g.recovered)) {
        return None;
    }
    let btn = CapsuleBtn::outline(
        "addons-restore-hidden",
        i18n::t("settings.addons.action.reset"),
    )
    .on_press(|_, _, cx| {
        cx.update_global::<ManifestContributesGlobal, _>(|g, _| {
            g.recovered.extend(g.hidden.iter().cloned())
        });
        cx.refresh_windows();
    });
    Some(status_banner(
        "addons-hidden-surfaces-banner".into(),
        I::Eye,
        PillTone::Info,
        i18n::t("settings.addons.packs.reset_done"),
        Some(btn.into_any_element()),
        cx,
    ))
}
