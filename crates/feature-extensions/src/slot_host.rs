//! Declarative UI slot host surfaces (`game_card_badge`, `sidebar_page`, and
//! `bigpicture_shelf`) backed by [`irori_extensions::ui_slot_runner`],
//! [`irori_ui::components::ui_slot_node_to_widget`], and a bounded 128-entry
//! LRU async [`SlotCache`].
//!
//! `game_page_section` is owned directly by `crates/feature-game/src/page/ext_slots.rs`.

mod cache;

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

pub(crate) use cache::build_slot_action_params;
pub use cache::{MAX_SLOT_CACHE_ENTRIES, SlotCache, SlotCacheKey};

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Global, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, rems,
};
use irori_core::{GameId, cmd_spec::CancellationToken};
use irori_extensions::ui_slot::{MAX_SHELF_ENTRIES, MAX_TEXT_CHARS};
use irori_extensions::ui_slot_runner::{
    invoke_slot_action, load_badge_slots, load_bigpicture_shelf_slots, load_sidebar_page_slots,
};
use irori_extensions::{
    CallCancelledError, RenderedSlotSection, UiSlotKind, UiSlotNode, UiSlotShelfEntry, WorkerKey,
    has_potential_ui_slot_extensions,
};
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::ext_slot::{
    apply_ext_slot_feedback, ext_slot_action_handler, render_ext_slot_widget,
};
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::ui_slot_node_to_widget;
use irori_ui::hooks::{AddonBpShelf, AddonBpShelfEntry, AddonSidebarEntry};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::AppState;
use irori_ui::toast;
use irori_ui::{Models, backend, models, run};
use serde_json::Value;

/// Request parameters for an asynchronous off-thread declarative UI slot query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotFetchRequest {
    pub slot: UiSlotKind,
    pub game: Option<GameId>,
    pub title: Option<String>,
}

/// Extract validated [`UiSlotShelfEntry`] rows from a `bigpicture_shelf` [`UiSlotNode::Shelf`].
pub fn ui_slot_shelf_to_entries(node: &UiSlotNode) -> Vec<UiSlotShelfEntry> {
    let UiSlotNode::Shelf { entries, .. } = node else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter_map(|e| {
            let (runner, app_name) = (e.runner.trim(), e.app_name.trim());
            let valid = !runner.is_empty()
                && !app_name.is_empty()
                && runner.chars().count() <= MAX_TEXT_CHARS
                && app_name.chars().count() <= MAX_TEXT_CHARS;
            (valid && seen.insert((runner.to_owned(), app_name.to_owned()))).then(|| {
                let subtitle = e
                    .subtitle
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.chars().take(MAX_TEXT_CHARS).collect());
                UiSlotShelfEntry {
                    runner: runner.to_owned(),
                    app_name: app_name.to_owned(),
                    subtitle,
                }
            })
        })
        .take(MAX_SHELF_ENTRIES)
        .collect()
}

/// Extract a Big Picture shelf payload from a validated `bigpicture_shelf` section.
pub fn extract_bp_shelf(section: &RenderedSlotSection) -> Option<AddonBpShelf> {
    let UiSlotNode::Shelf { title, .. } = &section.node else {
        return None;
    };
    let title: String = title.trim().chars().take(MAX_TEXT_CHARS).collect();
    if title.is_empty() {
        return None;
    }
    let entries = ui_slot_shelf_to_entries(&section.node)
        .into_iter()
        .map(|e| AddonBpShelfEntry {
            runner: e.runner,
            app_name: e.app_name,
            subtitle: e.subtitle,
        })
        .collect();
    Some(AddonBpShelf {
        extension_id: section.ext_id.clone(),
        title,
        entries,
    })
}

type ExtStateSnapshot = (bool, Vec<String>, Vec<String>);

const ALL_SLOT_BITS: u8 = 0x1F;

fn slot_bit(slot: &UiSlotKind) -> u8 {
    match slot {
        UiSlotKind::GameCardBadge => 1 << 0,
        UiSlotKind::SidebarPage => 1 << 1,
        UiSlotKind::BigpictureShelf => 1 << 2,
        UiSlotKind::GamePageSection => 1 << 3,
        UiSlotKind::Named { .. } => 1 << 4,
    }
}

/// Observable GPUI model notifying views on slot fetch completion or invalidation.
pub struct SlotHostModel {
    pub cache: Arc<SlotCache>,
    pub generation: u64,
    last_ext_state: ExtStateSnapshot,
    /// Cached bitmask of [`UiSlotKind`] values that have at least one enabled,
    /// non-auto-disabled extension (failing open for unregistered extensions).
    potential_mask: u8,
}

impl SlotHostModel {
    fn bump(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        cx.notify();
    }

    fn has_potential_slot(&self, slot: &UiSlotKind) -> bool {
        (self.potential_mask & slot_bit(slot)) != 0
    }
}

struct SlotHostGlobal {
    model: Entity<SlotHostModel>,
    _subscriptions: Vec<Subscription>,
}

impl Global for SlotHostGlobal {}

fn is_ext_suppressed(cx: &App) -> bool {
    cx.try_global::<AppState>()
        .is_some_and(|_| backend(cx).ext_host.is_suppressed())
}

fn enabled_extension_ids(cx: &App) -> Vec<String> {
    if cx.try_global::<AppState>().is_none() {
        return Vec::new();
    }
    backend(cx).settings.app().enabled_extensions.clone()
}

fn current_ext_state(cx: &App) -> ExtStateSnapshot {
    if cx.try_global::<AppState>().is_none() {
        return (false, Vec::new(), Vec::new());
    }
    let b = backend(cx);
    let enabled = b
        .ext_host
        .enabled_extensions_with(&b.settings.app().enabled_extensions);
    let auto_disabled = b.ext_host.auto_disabled_extensions();
    (b.ext_host.is_suppressed(), enabled, auto_disabled)
}

fn current_library_revision(cx: &App) -> u64 {
    if cx.try_global::<Models>().is_some() {
        models(cx).library.read(cx).snapshot.revision
    } else {
        cx.try_global::<SlotHostGlobal>()
            .map_or(0, |g| g.model.read(cx).cache.revision())
    }
}

fn game_title(id: &GameId, cx: &App) -> Option<String> {
    cx.try_global::<AppState>()
        .and_then(|_| backend(cx).game(id).map(|g| g.title.clone()))
}

fn compute_potential_slot_mask(cx: &App) -> u8 {
    if cx.try_global::<AppState>().is_none() {
        return 0;
    }
    let b = backend(cx);
    if b.ext_host.is_suppressed() {
        return 0;
    }
    let app = b.settings.app();
    let enabled = &app.enabled_extensions;
    if !has_potential_ui_slot_extensions(&b.ext_host, enabled) {
        return 0;
    }
    let candidates = b.ext_host.enabled_extensions_with(enabled);
    let mut mask = 0u8;
    for id in &candidates {
        if b.ext_host.is_auto_disabled(id) {
            continue;
        }
        match b.ext_host.registered_manifest(&WorkerKey::default_slot(id)) {
            Some(manifest) => {
                for slot in [
                    UiSlotKind::GameCardBadge,
                    UiSlotKind::SidebarPage,
                    UiSlotKind::BigpictureShelf,
                    UiSlotKind::GamePageSection,
                ] {
                    let slot_name = slot.as_str();
                    if manifest
                        .permissions
                        .ui_slots
                        .iter()
                        .any(|s| s == slot_name.as_ref())
                    {
                        mask |= slot_bit(&slot);
                    }
                }
                if manifest
                    .permissions
                    .ui_slots
                    .iter()
                    .any(|s| s.starts_with("slot:"))
                {
                    mask |= 1 << 4;
                }
            }
            // Not yet registered in the pool: fail open for all slots pending
            // lazy ConsentStore verification off-thread.
            None => return ALL_SLOT_BITS,
        }
        if mask == ALL_SLOT_BITS {
            break;
        }
    }
    mask
}

/// Lock-light, zero-I/O check indicating whether `slot` has any potentially
/// matching enabled extension. Returns `false` under safe mode, when zero
/// extensions are enabled, or when every enabled extension is already
/// registered without declaring `slot` (or auto-disabled).
pub fn has_potential_slot_extension(slot: UiSlotKind, cx: &App) -> bool {
    (compute_potential_slot_mask(cx) & slot_bit(&slot)) != 0
}

/// Recompute the cached O(1) potential-slot bitmask (call after out-of-band
/// extension registration, auto-disable changes, dev-session grants, or
/// `TrialRuntime` state transitions).
pub fn refresh_potential_slots(cx: &mut App) {
    let Some(model) = cx.try_global::<SlotHostGlobal>().map(|g| g.model.clone()) else {
        return;
    };
    let next_ext = current_ext_state(cx);
    let mask = compute_potential_slot_mask(cx);
    model.update(cx, |m, cx| {
        let ext_changed = m.last_ext_state != next_ext;
        m.potential_mask = mask;
        if ext_changed {
            m.last_ext_state = next_ext;
            m.cache.invalidate_on_extension_toggle();
            m.bump(cx);
            cx.refresh_windows();
        }
    });
}

/// Ensure the per-app [`SlotCache`] and reactive invalidation observers
/// (`Event::LibraryUpdated` via `models(cx).library` and settings/extension
/// changes via `models(cx).settings`) are installed.
pub fn install_slot_host(cx: &mut App) -> Entity<SlotHostModel> {
    if let Some(existing) = cx.try_global::<SlotHostGlobal>() {
        return existing.model.clone();
    }
    let cache = Arc::new(SlotCache::new());
    cache.invalidate(current_library_revision(cx));
    let last_ext_state = current_ext_state(cx);
    let potential_mask = compute_potential_slot_mask(cx);
    let model = cx.new(|_| SlotHostModel {
        cache: Arc::clone(&cache),
        generation: 0,
        last_ext_state,
        potential_mask,
    });

    let mut subs = Vec::new();
    if cx.try_global::<Models>().is_some() {
        let (lib_e, m_lib) = (models(cx).library.clone(), model.clone());
        subs.push(cx.observe(&lib_e, move |lib, cx| {
            let rev = lib.read(cx).snapshot.revision;
            let mask = compute_potential_slot_mask(cx);
            m_lib.update(cx, |m, cx| {
                m.potential_mask = mask;
                if m.cache.revision() != rev {
                    m.cache.invalidate(rev);
                    m.bump(cx);
                    cx.refresh_windows();
                }
            });
        }));
        let (set_e, m_set) = (models(cx).settings.clone(), model.clone());
        subs.push(cx.observe(&set_e, move |_, cx| {
            let ext = current_ext_state(cx);
            let mask = compute_potential_slot_mask(cx);
            m_set.update(cx, |m, cx| {
                m.potential_mask = mask;
                if m.last_ext_state != ext {
                    m.last_ext_state = ext;
                    m.cache.invalidate_on_extension_toggle();
                    m.bump(cx);
                    cx.refresh_windows();
                }
            });
        }));
    }
    cx.set_global(SlotHostGlobal {
        model: model.clone(),
        _subscriptions: subs,
    });
    model
}

/// Explicitly invalidate all cached declarative slots after an extension toggle.
pub fn invalidate_slots(cx: &mut App) {
    let model = install_slot_host(cx);
    let next_ext = current_ext_state(cx);
    let mask = compute_potential_slot_mask(cx);
    model.update(cx, |m, cx| {
        m.last_ext_state = next_ext;
        m.potential_mask = mask;
        m.cache.invalidate_on_extension_toggle();
        m.bump(cx);
        cx.refresh_windows();
    });
}

/// Drop cached declarative UI slot outputs without notifying or tearing down
/// observers (used during tray hide and background memory reclamation).
pub fn clear_slot_cache(cx: &mut App) {
    if let Some(model) = cx.try_global::<SlotHostGlobal>().map(|g| g.model.clone()) {
        model.update(cx, |m, _| {
            m.cache.invalidate_on_extension_toggle();
        });
    }
}

/// True when `sidebar_page` slots are still being fetched asynchronously for
/// the current library revision (e.g. immediately after tray reopen or
/// background cache eviction), so the shell should keep `ActiveAddonPage`
/// selected until the fetch finishes.
pub fn is_sidebar_page_loading(cx: &App) -> bool {
    if is_ext_suppressed(cx) {
        return false;
    }
    if let Some(global) = cx.try_global::<SlotHostGlobal>() {
        let model = global.model.read(cx);
        let rev = current_library_revision(cx);
        if model
            .cache
            .get_arc(UiSlotKind::SidebarPage, "", rev)
            .is_some()
        {
            return false;
        }
        return model.has_potential_slot(&UiSlotKind::SidebarPage);
    }
    has_potential_slot_extension(UiSlotKind::SidebarPage, cx)
}

fn spawn_slot_fetch(
    model: Entity<SlotHostModel>,
    req: SlotFetchRequest,
    scope_key: String,
    library_revision: u64,
    cx: &App,
) -> bool {
    if !has_potential_slot_extension(req.slot.clone(), cx) {
        return false;
    }
    let cache = Arc::clone(&model.read(cx).cache);
    let key = SlotCacheKey::new(req.slot.clone(), scope_key, library_revision);
    let Some((epoch, cancel)) = cache.begin_fetch(&key) else {
        return false;
    };
    let host = Arc::clone(&backend(cx).ext_host);
    let enabled = enabled_extension_ids(cx);
    let task = run(cx, async move {
        let sections = match req.slot {
            UiSlotKind::GameCardBadge => {
                let Some(game) = req.game else {
                    return Ok(Vec::new());
                };
                let title = req.title.unwrap_or_else(|| game.app_name.to_string());
                load_badge_slots(
                    host,
                    enabled,
                    game.runner.id(),
                    &game.app_name,
                    &title,
                    cancel,
                )
                .await
            }
            UiSlotKind::SidebarPage => load_sidebar_page_slots(host, enabled, cancel).await,
            UiSlotKind::BigpictureShelf => load_bigpicture_shelf_slots(host, enabled, cancel).await,
            UiSlotKind::GamePageSection => Vec::new(),
            UiSlotKind::Named { .. } => {
                let mut payload = build_slot_action_params(
                    req.slot.clone(),
                    "",
                    req.game
                        .as_ref()
                        .map(|g| (g, req.title.as_deref().unwrap_or(g.app_name.as_ref()))),
                );
                if let Value::Object(map) = &mut payload {
                    map.remove("action_id");
                }
                irori_extensions::load_slots_for_kind(host, enabled, req.slot, payload, cancel)
                    .await
            }
        };
        Ok(sections)
    });
    cx.to_async()
        .spawn(async move |cx| {
            let fetched = task.await.unwrap_or_else(|err| {
                tracing::warn!(error = %err, "background ui.slot fetch task failed");
                Vec::new()
            });
            let inserted = cache.finish_fetch(key, epoch, fetched);
            cx.update(|cx| {
                // Recompute potential-slot mask after fetch completion so lazy
                // manifest registration or kill-switch auto-disables take effect.
                let mask = compute_potential_slot_mask(cx);
                let next_ext = current_ext_state(cx);
                model.update(cx, |m, cx| {
                    m.potential_mask = mask;
                    m.last_ext_state = next_ext;
                    if inserted {
                        m.bump(cx);
                        cx.refresh_windows();
                    }
                });
            });
        })
        .detach();
    true
}

/// Schedule an asynchronous background `ui.slot` query via [`irori_ui::run`].
pub fn request_slot_fetch(
    req: SlotFetchRequest,
    scope_key: String,
    library_revision: u64,
    cx: &mut App,
) -> bool {
    let mask = compute_potential_slot_mask(cx);
    if let Some(model) = cx.try_global::<SlotHostGlobal>().map(|g| g.model.clone()) {
        model.update(cx, |m, _| m.potential_mask = mask);
    }
    if (mask & slot_bit(&req.slot)) == 0 {
        return false;
    }
    let model = install_slot_host(cx);
    spawn_slot_fetch(model, req, scope_key, library_revision, cx)
}

fn refresh_slot_now(slot: UiSlotKind, game: Option<&GameId>, scope_key: &str, cx: &mut App) {
    let slot_for_inv = slot.clone();
    install_slot_host(cx).update(cx, |m, cx| {
        m.cache.invalidate_slot(slot_for_inv, scope_key);
        m.bump(cx);
    });
    let req = SlotFetchRequest {
        slot,
        game: game.cloned(),
        title: game.and_then(|g| game_title(g, cx)),
    };
    request_slot_fetch(req, scope_key.to_owned(), current_library_revision(cx), cx);
}

/// Prefetch `game_card_badge` slot data off-thread.
pub fn ensure_game_card_badges(id: &GameId, title: &str, cx: &mut App) {
    let req = SlotFetchRequest {
        slot: UiSlotKind::GameCardBadge,
        game: Some(id.clone()),
        title: Some(title.to_owned()),
    };
    request_slot_fetch(req, id.key(), current_library_revision(cx), cx);
}

/// Prefetch `sidebar_page` slot data off-thread.
pub fn ensure_sidebar_pages(cx: &mut App) {
    let req = SlotFetchRequest {
        slot: UiSlotKind::SidebarPage,
        game: None,
        title: None,
    };
    request_slot_fetch(req, String::new(), current_library_revision(cx), cx);
}

/// Prefetch `bigpicture_shelf` slot data off-thread.
pub fn ensure_bp_extension_shelves(cx: &mut App) {
    let req = SlotFetchRequest {
        slot: UiSlotKind::BigpictureShelf,
        game: None,
        title: None,
    };
    request_slot_fetch(req, String::new(), current_library_revision(cx), cx);
}

fn cached_or_fetch(
    slot: UiSlotKind,
    game: Option<&GameId>,
    scope_key: &str,
    cx: &App,
) -> Option<Arc<[RenderedSlotSection]>> {
    if is_ext_suppressed(cx) {
        return None;
    }
    if let Some(global) = cx.try_global::<SlotHostGlobal>() {
        let model = global.model.read(cx);
        let cache_empty = model.cache.is_empty_fast();
        if !cache_empty {
            let rev = current_library_revision(cx);
            if let Some(sections) = model.cache.get_arc(slot.clone(), scope_key, rev) {
                return Some(sections);
            }
        }
        if !model.has_potential_slot(&slot) {
            return None;
        }
        let req = SlotFetchRequest {
            slot,
            game: game.cloned(),
            title: game.map(|g| game_title(g, cx).unwrap_or_else(|| g.app_name.to_string())),
        };
        let rev = current_library_revision(cx);
        spawn_slot_fetch(global.model.clone(), req, scope_key.to_owned(), rev, cx);
        return None;
    }
    if !has_potential_slot_extension(slot.clone(), cx) {
        return None;
    }
    let req = SlotFetchRequest {
        slot,
        game: game.cloned(),
        title: game.map(|g| game_title(g, cx).unwrap_or_else(|| g.app_name.to_string())),
    };
    let scope = scope_key.to_owned();
    cx.to_async()
        .spawn(async move |cx| {
            cx.update(|cx| {
                let rev = current_library_revision(cx);
                request_slot_fetch(req, scope, rev, cx);
            });
        })
        .detach();
    None
}

/// Render cached `game_card_badge` declarative elements for `id` (zero IPC on the UI thread).
pub fn game_card_badges(id: &GameId, cx: &App) -> Vec<AnyElement> {
    if is_ext_suppressed(cx) {
        return Vec::new();
    }
    // O(1) zero-allocation fast path: skip `id.key()` String allocation when no
    // badge entries are cached and no extension can supply `game_card_badge`.
    if let Some(global) = cx.try_global::<SlotHostGlobal>() {
        let m = global.model.read(cx);
        if m.cache.is_empty_fast() && !m.has_potential_slot(&UiSlotKind::GameCardBadge) {
            return Vec::new();
        }
    }
    let scope_key = id.key();
    let Some(sections) = cached_or_fetch(UiSlotKind::GameCardBadge, Some(id), &scope_key, cx)
    else {
        return Vec::new();
    };
    sections
        .iter()
        .filter_map(|sec| {
            let widget = ui_slot_node_to_widget(&sec.node)?;
            Some(render_ext_slot_widget(&sec.ext_id, &widget, None, cx))
        })
        .collect()
}

struct SidebarSlotPageView {
    ext_id: String,
    title: SharedString,
    action_cancel: Option<CancellationToken>,
    _sub: Subscription,
}

impl Drop for SidebarSlotPageView {
    fn drop(&mut self) {
        if let Some(token) = self.action_cancel.take() {
            token.cancel();
        }
    }
}

impl SidebarSlotPageView {
    fn dispatch_action(&mut self, action_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if cx.try_global::<AppState>().is_none() || is_ext_suppressed(cx) {
            return;
        }
        if let Some(prev) = self.action_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.action_cancel = Some(cancel.clone());

        let ext_id = self.ext_id.clone();
        let target_id = ext_id.clone();
        let host = Arc::clone(&backend(cx).ext_host);
        let params = build_slot_action_params(UiSlotKind::SidebarPage, &action_id, None);
        let guard = cancel.clone();
        let task = run(cx, async move {
            invoke_slot_action(host, target_id, UiSlotKind::SidebarPage, params, cancel).await
        });
        window
            .spawn(cx, async move |cx| {
                let res = task.await;
                if guard.is_cancelled() {
                    return;
                }
                if let Err(e) = cx.update(|w, cx| match res {
                    Ok(out) => {
                        apply_ext_slot_feedback(
                            out.copy_text,
                            out.notice,
                            t("manage.addons.slot.copied"),
                            w,
                            cx,
                        );
                        if let Some(node) = out.node {
                            let model = install_slot_host(cx);
                            model.update(cx, |m, cx| {
                                if m.cache.replace_section_node(
                                    UiSlotKind::SidebarPage,
                                    "",
                                    &ext_id,
                                    node,
                                ) {
                                    m.bump(cx);
                                    cx.refresh_windows();
                                }
                            });
                        }
                    }
                    Err(err) if !CallCancelledError::is_in(&err) => {
                        tracing::warn!(ext_id = %ext_id, error = %err, "extension ui.action failed");
                        let title = t_args("manage.addons.slot.action_failed", &[("ext", &ext_id)]);
                        toast::notify_error(title, &err, w, cx);
                    }
                    Err(_) => {}
                }) {
                    tracing::debug!("sidebar slot action UI update dropped: {e:#}");
                }
            })
            .detach();
    }

    fn render_section(
        &self,
        section: &RenderedSlotSection,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let widget = ui_slot_node_to_widget(&section.node)?;
        let weak = cx.entity().downgrade();
        let cb = ext_slot_action_handler(move |action_id, window, cx| {
            if let Some(entity) = weak.upgrade() {
                entity.update(cx, |this, cx| this.dispatch_action(action_id, window, cx));
            }
        });
        Some(render_ext_slot_widget(
            &section.ext_id,
            &widget,
            Some(cb),
            cx,
        ))
    }
}

impl Render for SidebarSlotPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rev = current_library_revision(cx);
        let cached = if is_ext_suppressed(cx) {
            None
        } else {
            install_slot_host(cx)
                .read(cx)
                .cache
                .get_arc(UiSlotKind::SidebarPage, "", rev)
        };
        let loading = cached.is_none() && has_potential_slot_extension(UiSlotKind::SidebarPage, cx);
        if loading {
            ensure_sidebar_pages(cx);
        }
        let content = cached
            .as_deref()
            .and_then(|list| list.iter().find(|sec| sec.ext_id == self.ext_id))
            .and_then(|sec| self.render_section(sec, cx))
            .unwrap_or_else(|| {
                let msg = if loading {
                    t("shell.addons.slot.loading")
                } else {
                    t("shell.addons.slot.empty")
                };
                muted_xs(msg, cx).into_any_element()
            });
        let refresh = cap_btn_xs(
            ElementId::Name(format!("ext-sidebar-refresh-{}", self.ext_id).into()),
            CapsuleBtnVariant::Outline,
            None,
            t("shell.addons.slot.refresh"),
            move |_, _, cx| refresh_slot_now(UiSlotKind::SidebarPage, None, "", cx),
        );
        v_flex()
            .size_full()
            .overflow_y_scrollbar()
            .p(rems(1.25))
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(52.0))
                    .gap(rems(0.75))
                    .child(
                        row_between()
                            .child(heading_xs(self.title.clone(), cx))
                            .child(refresh),
                    )
                    .child(content),
            )
    }
}

/// Return declarative `sidebar_page` entries from the non-blocking [`SlotCache`].
pub fn sidebar_pages(cx: &App) -> Vec<AddonSidebarEntry> {
    let Some(sections) = cached_or_fetch(UiSlotKind::SidebarPage, None, "", cx) else {
        return Vec::new();
    };
    sections
        .iter()
        .map(|sec| {
            let title: SharedString = if sec.ext_name.trim().is_empty() {
                sec.ext_id.clone().into()
            } else {
                sec.ext_name.clone().into()
            };
            let (id, label) = (sec.ext_id.clone(), title.clone());
            AddonSidebarEntry {
                ext_id: sec.ext_id.clone(),
                title,
                render_page: Rc::new(move |_, cx| {
                    let (ext_id, title) = (id.clone(), label.clone());
                    cx.new(|cx| {
                        let model = install_slot_host(cx);
                        let _sub = cx.observe(&model, |_, _, cx| cx.notify());
                        SidebarSlotPageView {
                            ext_id,
                            title,
                            action_cancel: None,
                            _sub,
                        }
                    })
                    .into()
                }),
            }
        })
        .collect()
}

/// Return cached `bigpicture_shelf` data contributed by enabled extensions.
pub fn bp_extension_shelves(cx: &App) -> Vec<AddonBpShelf> {
    let Some(sections) = cached_or_fetch(UiSlotKind::BigpictureShelf, None, "", cx) else {
        return Vec::new();
    };
    sections.iter().filter_map(extract_bp_shelf).collect()
}

#[cfg(test)]
#[path = "slot_host_tests.rs"]
mod tests;
