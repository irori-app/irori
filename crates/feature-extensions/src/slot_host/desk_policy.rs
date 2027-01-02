//! Live app-state mirror, async manifest `contributes` loader,
//! `PublishedDataStore` sync, and desktop/Big Screen policy helpers.

#[path = "desk_policy_ops.rs"]
mod ops;
pub(crate) use ops::*;

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use gpui_kit::assets::IconName as I;
use gpui_kit::component::{
    Icon,
    menu::{PopupMenu, PopupMenuItem},
};
use gpui_kit::{App, BorrowAppContext as _, Global, Window};
use irori_core::{GameId, cmd_spec::CancellationToken};
use irori_extensions::ui_slot::surface::sanitize_clean_text;
use irori_ui::{backend, i18n, run};
use serde_json::{Map, Value, json};

pub const MAX_GAME_FIELDS: usize = 8;
pub const MAX_SET_VIEW_SEARCH_CHARS: usize = 256;

type ExtScopeMap = BTreeMap<String, BTreeMap<String, Value>>;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuContrib {
    pub ext_id: String,
    pub command: String,
    pub label: String,
    pub submenu: Option<String>,
    pub when: Option<String>,
    pub checked_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MomentCandidate {
    pub ext_id: String,
    pub on: String,
    pub surface: String,
    pub modes: Vec<String>,
    pub when_setting: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct LiveDesktopState {
    pub mode: &'static str,
    pub scheme: &'static str,
    pub active_route: String,
    pub active_ext_route_owner: Option<String>,
    pub library_mode: String,
    pub sort: Option<String>,
    pub sort_owner: Option<String>,
    pub filter: Option<String>,
    pub filter_owner: Option<String>,
    pub selected_count: usize,
    pub grid_policy: Option<Value>,
    pub pending_view_patch: Option<Map<String, Value>>,
    pub pending_action: Option<String>,
}
impl Global for LiveDesktopState {}

pub fn update_live_desktop_state(cx: &mut App, f: impl FnOnce(&mut LiveDesktopState)) {
    if cx.try_global::<LiveDesktopState>().is_none() {
        cx.set_global(LiveDesktopState::default());
    }
    cx.update_global::<LiveDesktopState, _>(|s, _| f(s));
}

#[derive(Default, Clone)]
pub(crate) struct ManifestContributesGlobal {
    pub rev: u64,
    pub loading_rev: Option<u64>,
    pub library_add_menu: Vec<MenuContrib>,
    pub game_menu: Vec<MenuContrib>,
    pub replaces: BTreeMap<String, String>,
    pub(crate) moments: Vec<MomentCandidate>,
    pub moments_fired: HashSet<(String, String)>,
    pub hidden: HashSet<String>,
    pub recovered: HashSet<String>,
}
impl Global for ManifestContributesGlobal {}

#[derive(Default, Clone)]
pub(crate) struct GameFieldsGlobal {
    pub specs: Vec<GameFieldSpec>,
    pub game_data: BTreeMap<String, ExtScopeMap>,
    pub last_ver: (u64, u64, u64),
}
impl Global for GameFieldsGlobal {}

fn mk_menu_item(it: MenuContrib, chk: bool, args: Option<Value>) -> PopupMenuItem {
    let (eid, cmd) = (it.ext_id, it.command);
    PopupMenuItem::new(it.label)
        .icon(if chk { I::Check } else { I::Puzzle })
        .on_click(move |_, w, cx| {
            super::commands::dispatch(
                eid.clone(),
                cmd.clone(),
                args.clone(),
                CancellationToken::new(),
                w,
                cx,
            );
        })
}

pub(crate) fn append_library_add_menu(
    mut menu: PopupMenu,
    _w: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    if super::is_ext_suppressed(cx) || irori_ui::models::viewer_mode(cx) {
        return menu;
    }
    let items = cx
        .try_global::<ManifestContributesGlobal>()
        .map_or_else(Vec::new, |g| g.library_add_menu.clone());
    if !items.is_empty() {
        menu = menu.separator();
        for it in items.into_iter().take(6) {
            menu = menu.item(mk_menu_item(it, false, None));
        }
    }
    menu
}

pub(crate) fn sync_library_live_state(
    mode: &str,
    sort: Option<&str>,
    filter: Option<&str>,
    selected_keys: &[String],
    cx: &mut App,
) -> (Option<String>, Option<String>, bool) {
    if let Ok(cbs) = super::quick_dialogs::ui_bridge().callbacks.read()
        && let Some(on_sel) = &cbs.on_selected
    {
        on_sel(selected_keys);
    }
    let mut out = (None, None, false);
    update_live_desktop_state(cx, |st| {
        st.library_mode = mode.to_owned();
        if let Some(so) = sort {
            (st.sort, st.sort_owner) = (Some(so.to_owned()), None);
        }
        if let Some(fi) = filter {
            (st.filter, st.filter_owner) = (Some(fi.to_owned()), None);
        }
        st.selected_count = selected_keys.len();
        let p = st.pending_view_patch.take();
        let ps = |k| {
            p.as_ref()
                .and_then(|m| m.get(k)?.as_str())
                .map(str::to_owned)
        };
        out = (
            ps("mode"),
            ps("search"),
            st.pending_action.take().as_deref() == Some("library.refresh"),
        );
    });
    out
}

pub(crate) fn append_ext_game_menu(
    mut menu: PopupMenu,
    id: &GameId,
    installed: bool,
    favourite: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    if super::is_ext_suppressed(cx) || irori_ui::models::viewer_mode(cx) {
        return menu;
    }
    let items = cx
        .try_global::<ManifestContributesGlobal>()
        .map(|g| g.game_menu.clone())
        .unwrap_or_default();
    if items.is_empty() {
        return menu;
    }
    let (store, gk) = (id.runner.id(), id.key());
    let (mut top, mut subs) = (
        Vec::new(),
        BTreeMap::<String, Vec<(MenuContrib, bool)>>::new(),
    );
    for it in items {
        if it
            .when
            .as_deref()
            .is_some_and(|w| !eval_game_when(w, installed, favourite, store, &gk, cx))
        {
            continue;
        }
        let chk = it.checked_key.as_deref().is_some_and(|k| {
            cx.try_global::<GameFieldsGlobal>()
                .and_then(|g| g.game_data.get(&gk)?.get(&it.ext_id)?.get(k))
                .is_some_and(is_truthy)
        });
        match &it.submenu {
            Some(s) => subs.entry(s.clone()).or_default().push((it, chk)),
            None => top.push((it, chk)),
        }
    }
    let arg = Some(json!({ "game_key": gk }));
    for (it, chk) in top.into_iter().take(8) {
        menu = menu.item(mk_menu_item(it, chk, arg.clone()));
    }
    for (title, group) in subs.into_iter().take(4) {
        let a2 = arg.clone();
        menu = menu.submenu_with_icon(
            Some(Icon::new(I::Puzzle)),
            title,
            window,
            cx,
            move |mut sub, _, _| {
                for (it, chk) in group.iter().take(8).cloned() {
                    sub = sub.item(mk_menu_item(it, chk, a2.clone()));
                }
                sub
            },
        );
    }
    menu
}

pub(super) fn is_truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => false,
    }
}

pub(crate) fn resolve_game_fields(
    specs: &[GameFieldSpec],
    ext_data: &ExtScopeMap,
    surface_filter: &str,
) -> Vec<ResolvedGameField> {
    specs
        .iter()
        .filter(|s| s.surface == surface_filter || s.surface == "both")
        .filter_map(|s| {
            let ext = ext_data.get(&s.ext_id)?;
            let value = match ext.get(&s.data_key)? {
                Value::Bool(b) => b.to_string(),
                Value::Number(n) => match (s.format.as_deref(), n.as_i64()) {
                    (Some("grouped"), Some(i)) => {
                        let abs = i18n::format_int(i.unsigned_abs());
                        if i < 0 { format!("-{abs}") } else { abs }
                    }
                    _ => n.to_string(),
                },
                Value::String(raw) => sanitize_clean_text("game_field", raw, 120, false)
                    .ok()
                    .filter(|c| !c.trim().is_empty())?,
                _ => return None,
            };
            let tooltip = s
                .tooltip_from
                .as_deref()
                .and_then(|tk| ext.get(tk)?.as_str())
                .and_then(|raw| sanitize_clean_text("game_field.tooltip", raw, 240, false).ok());
            Some(ResolvedGameField {
                ext_id: s.ext_id.clone(),
                id: s.id.clone(),
                label: s.label.clone(),
                value,
                tooltip,
                tone: s.tone.clone(),
                command: s.command.clone(),
            })
        })
        .take(MAX_GAME_FIELDS)
        .collect()
}

pub(super) fn render_game_field_rows(
    game_id: &GameId,
    surface: &str,
    cx: &App,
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

fn put_val(m: &mut ExtScopeMap, ext_id: &str, key: &str, val: Value) {
    m.entry(ext_id.to_owned())
        .or_default()
        .insert(key.to_owned(), val);
}

type KeyRow = (String, String, String, Option<String>, String);
type ParsedAll = (
    Vec<GameFieldSpec>,
    Vec<KeyRow>,
    Vec<super::search_bridge::ExtSearchProvider>,
    ManifestContributesGlobal,
);

fn jstr<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}
fn jstr2<'a>(v: &'a Value, a: &str, b: &str) -> Option<&'a str> {
    jstr(v, a).or_else(|| jstr(v, b))
}
fn jopt(v: &Value, k: &str) -> Option<String> {
    jstr(v, k).map(str::to_owned)
}
fn jarr<'a>(v: &'a Map<String, Value>, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}
fn parse_menus(
    ext_id: &str,
    items: &[Value],
    tr: &dyn Fn(&str) -> String,
    dst: &mut Vec<MenuContrib>,
) {
    dst.extend(items.iter().filter_map(|it| {
        Some(MenuContrib {
            ext_id: ext_id.into(),
            command: jstr(it, "command")?.into(),
            label: tr(jstr(it, "label")?),
            submenu: jstr(it, "submenu").map(tr),
            when: jopt(it, "when"),
            checked_key: jopt(it, "checked"),
        })
    }));
}

async fn parse_all_contributes(
    host: Arc<irori_extensions::ExtHostManager>,
    rev: u64,
    lang: String,
) -> ParsedAll {
    let (mut fields, mut keys, mut search) = (Vec::new(), Vec::new(), Vec::new());
    let mut contribs = ManifestContributesGlobal {
        rev,
        ..Default::default()
    };
    let Some(caps) = host.host_capabilities() else {
        return (fields, keys, search, contribs);
    };
    for m in host.enabled_manifests() {
        let Ok(bytes) =
            tokio::fs::read(caps.layout().bundle_dir(&m.id).join("extension.json")).await
        else {
            continue;
        };
        let Ok(raw) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let Some(c) = raw.get("contributes").and_then(Value::as_object) else {
            continue;
        };
        let tmap: BTreeMap<String, BTreeMap<String, String>> = raw
            .get("translations")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let tr = |s: &str| {
            irori_extensions::dx::lint::resolve_manifest_translation(&tmap, &lang, s).to_owned()
        };
        let own: HashSet<String> = m.commands.iter().map(|x| x.action_id.clone()).collect();
        fields.extend(
            jarr(c, "game_fields")
                .iter()
                .take(MAX_GAME_FIELDS)
                .filter_map(|f| {
                    Some(GameFieldSpec {
                        ext_id: m.id.clone(),
                        id: jstr(f, "id")?.into(),
                        label: tr(jstr(f, "label")?),
                        data_key: jstr2(f, "data_key", "dataKey")?.into(),
                        surface: jstr(f, "surface").unwrap_or("details").into(),
                        format: jopt(f, "format"),
                        tone: jopt(f, "tone"),
                        tooltip_from: jstr2(f, "tooltip_from", "tooltipFrom").map(str::to_owned),
                        command: jopt(f, "command"),
                    })
                }),
        );
        keys.extend(
            jarr(c, "keybindings")
                .iter()
                .take(super::desk_keys::MAX_EXT_KEYBINDINGS)
                .filter_map(|kb| {
                    let cmd = jstr(kb, "command")?;
                    Some((
                        m.id.clone(),
                        cmd.into(),
                        jstr2(kb, "key", "keys")?.into(),
                        jopt(kb, "when"),
                        tr(jstr(kb, "label").unwrap_or(cmd)),
                    ))
                }),
        );
        search.extend(jarr(c, "search").iter().filter_map(|sp| {
            Some(super::search_bridge::ExtSearchProvider {
                ext_id: m.id.clone(),
                keyword: jstr(sp, "keyword")?.to_ascii_lowercase(),
                label: tr(jstr(sp, "label").unwrap_or(&m.name)),
                own_commands: own.clone(),
            })
        }));
        let targets = |key| {
            jarr(c, key)
                .iter()
                .filter_map(|v| v.as_str().or_else(|| jstr(v, "target")))
        };
        contribs
            .hidden
            .extend(targets("hide").map(str::to_ascii_lowercase));
        parse_menus(
            &m.id,
            jarr(c, "library_add_menu"),
            &tr,
            &mut contribs.library_add_menu,
        );
        parse_menus(&m.id, jarr(c, "game_menu"), &tr, &mut contribs.game_menu);
        for t in targets("replaces").filter(|t| is_authorized_replacement(t)) {
            contribs
                .replaces
                .entry(t.into())
                .or_insert_with(|| m.id.clone());
        }
        contribs
            .moments
            .extend(jarr(c, "moments").iter().filter_map(|mo| {
                Some(MomentCandidate {
                    ext_id: m.id.clone(),
                    on: jstr(mo, "on")?.into(),
                    surface: jstr(mo, "surface")?.into(),
                    modes: mo
                        .get("modes")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default(),
                    when_setting: jstr2(mo, "when_setting", "whenSetting").map(str::to_owned),
                })
            }));
    }
    (fields, keys, search, contribs)
}

pub(crate) fn sync_published_data(cx: &mut App) {
    if cx.try_global::<irori_ui::state::AppState>().is_none() {
        return;
    }
    let b = backend(cx);
    if b.ext_host.is_suppressed() {
        irori_ui_widgets::v2_runtime::set_ext_data(Arc::default(), cx);
        return;
    }
    let ext_rev = b.ext_host.extension_revision();
    let mut mg = cx
        .try_global::<ManifestContributesGlobal>()
        .cloned()
        .unwrap_or_default();
    if mg.rev != ext_rev
        && mg.loading_rev != Some(ext_rev)
        && !b.ext_host.enabled_manifests().is_empty()
    {
        mg.loading_rev = Some(ext_rev);
        cx.set_global(mg);
        let (host, lang) = (b.ext_host.clone(), i18n::language());
        let task = run(cx, async move {
            Ok(parse_all_contributes(host, ext_rev, lang).await)
        });
        cx.spawn(async move |cx| {
            let Ok((fields, keys, search, mut contribs)) = task.await else {
                return;
            };
            cx.update(|cx| {
                if backend(cx).ext_host.extension_revision() != ext_rev {
                    return;
                }
                super::desk_keys::sync_declarative_bindings(keys, cx);
                super::search_bridge::set_search_providers(search, cx);
                if let Some(prev) = cx.try_global::<ManifestContributesGlobal>() {
                    (contribs.recovered, contribs.moments_fired) =
                        (prev.recovered.clone(), prev.moments_fired.clone());
                }
                let mut gf = cx
                    .try_global::<GameFieldsGlobal>()
                    .cloned()
                    .unwrap_or_default();
                gf.specs = fields;
                cx.set_global(gf);
                cx.set_global(contribs);
                cx.refresh_windows();
            });
        })
        .detach();
    }
    let caps = b.ext_host.host_capabilities();
    let (coll_rev, colls) = crate::ext_collections::current_with_rev(cx);
    let ver = (
        caps.as_ref().map_or(0, |c| c.data_store().epoch()),
        ext_rev,
        coll_rev,
    );
    let prev = cx.try_global::<GameFieldsGlobal>();
    if prev.is_some_and(|g| g.last_ver == ver) {
        return;
    }
    let specs = prev.map(|g| g.specs.clone()).unwrap_or_default();
    let (mut v2_global, mut game_data) =
        (ExtScopeMap::new(), BTreeMap::<String, ExtScopeMap>::new());
    if let Some(store) = caps.as_ref().map(|c| c.data_store()) {
        for m in b.ext_host.enabled_manifests() {
            for spec in &m.permissions.data {
                if spec.scope == irori_addon_options::DataScope::Global {
                    if let Some(v) = store.read_global(&m.id, &spec.key) {
                        put_val(&mut v2_global, &m.id, &spec.key, v);
                    }
                } else {
                    for (gk, v) in store.read_game_map(&m.id, &spec.key) {
                        put_val(game_data.entry(gk).or_default(), &m.id, &spec.key, v);
                    }
                }
            }
        }
    }
    for c in colls.iter().filter(|c| c.public) {
        if let Some(v) = c
            .value
            .clone()
            .map(Value::String)
            .or_else(|| c.metric.map(Value::from))
        {
            put_val(&mut v2_global, &c.ext_id, &c.id, v);
        }
        for (gk, val) in &c.values {
            put_val(
                game_data.entry(gk.clone()).or_default(),
                &c.ext_id,
                &c.id,
                Value::String(val.clone()),
            );
        }
    }
    game_data.insert("__global__".into(), v2_global.clone());
    irori_ui_widgets::v2_runtime::set_ext_data(Arc::new(v2_global), cx);
    cx.set_global(GameFieldsGlobal {
        specs,
        game_data,
        last_ver: ver,
    });
}

pub(crate) fn eval_game_when(
    expr: &str,
    installed: bool,
    favourite: bool,
    store: &str,
    game_key: &str,
    cx: &App,
) -> bool {
    let e = expr.trim();
    if let Some(inner) = e.strip_prefix('!') {
        return !eval_game_when(inner, installed, favourite, store, game_key, cx);
    }
    match e {
        "" => true,
        "game.installed" => installed,
        "game.favorite" | "game.favourite" => favourite,
        _ if e.starts_with("game.store ==") => e
            .trim_start_matches("game.store ==")
            .trim()
            .trim_matches(['"', '\''])
            .eq_ignore_ascii_case(store),
        _ => e
            .strip_prefix("ext.")
            .and_then(|r| r.rsplit_once('.'))
            .is_none_or(|(eid, key)| {
                cx.try_global::<GameFieldsGlobal>()
                    .and_then(|g| {
                        g.game_data
                            .get(game_key)
                            .or_else(|| g.game_data.get("__global__"))
                    })
                    .and_then(|m| m.get(eid)?.get(key))
                    .is_some_and(is_truthy)
            }),
    }
}

pub fn is_surface_hidden(target: &str, cx: &App) -> bool {
    let Some(g) = cx.try_global::<ManifestContributesGlobal>() else {
        return false;
    };
    let norm = target.trim().to_ascii_lowercase();
    g.hidden.contains(&norm) && may_hide_surface(&norm, &g.recovered)
}

pub fn trigger_moments(trigger: &str, mode: &str, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    if b.ext_host.is_suppressed() {
        return;
    }
    let Some(g) = cx
        .try_global::<ManifestContributesGlobal>()
        .filter(|g| !g.moments.is_empty())
        .cloned()
    else {
        return;
    };
    let enabled: HashSet<String> = b
        .ext_host
        .enabled_manifests()
        .into_iter()
        .map(|m| m.id)
        .collect();
    for c in preflight_moments(&g.moments, &enabled, &BTreeMap::new(), trigger, mode, false) {
        let key = (c.ext_id.clone(), c.on.clone());
        if g.moments_fired.contains(&key) {
            continue;
        }
        cx.update_global::<ManifestContributesGlobal, _>(|m, _| {
            m.moments_fired.insert(key);
        });
        super::surface_bridge::spawn_surface_turn(
            c.ext_id,
            c.surface.clone(),
            json!({ "phase": "open", "surface": c.surface }),
            false,
            window,
            cx,
        );
    }
}

#[cfg(test)]
#[path = "desk_policy_tests.rs"]
mod tests;
