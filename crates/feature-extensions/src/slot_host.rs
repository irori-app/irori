//! Declarative UI slot host surfaces (`game_card_badge`, `sidebar_page`, and
//! `bigpicture_shelf`) backed by [`irori_extensions::ui_slot_runner`],
//! [`irori_ui::components::ui_slot_node_to_widget`], and a bounded 128-entry
//! LRU async [`SlotCache`].
//!
//! `game_page_section` is owned directly by `crates/feature-game/src/page/ext_slots.rs`.

mod bridge;
mod cache;
mod commands;
pub mod desk_keys;
pub mod desk_policy;
mod desktop;
pub(crate) use desktop::bars;
pub use desktop::{render_header_actions, wrap_shell_regions};
mod named_action;
pub mod placement;
pub mod quick_dialogs;
pub mod search_bridge;
mod sidebar_view;
mod suggestions;
pub mod surface_bridge;
pub use commands::{SidebarCommand, palette_commands, run_palette_command};

pub(crate) fn run_palette_command_by_id(
    ext_id: String,
    action_id: String,
    window: &mut Window,
    cx: &mut App,
) {
    commands::dispatch(
        ext_id,
        action_id,
        None,
        CancellationToken::new(),
        window,
        cx,
    );
}

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

pub use cache::{MAX_SLOT_CACHE_ENTRIES, SlotCache, SlotCacheKey};
use irori_core::cmd_spec::CancellationToken;
use sidebar_view::SidebarSlotPageView;

use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Global, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, GameInfo};
use irori_extensions::ui_slot::{MAX_SHELF_ENTRIES, MAX_TEXT_CHARS};
use irori_extensions::ui_slot_runner::{
    load_badge_slots, load_bigpicture_shelf_slots, load_sidebar_page_slots, load_slots_for_kind,
};
use irori_extensions::{
    RenderedSlotSection, UiSlotKind, UiSlotNode, UiSlotShelfEntry, WorkerKey, current_os_name,
    has_potential_ui_slot_extensions,
};
use irori_ui::components::ext_slot::render_ext_slot_widget;
use irori_ui::components::layout::{heading_xs, muted_xs};
use irori_ui::components::ui_slot_node_to_widget;
use irori_ui::hooks::{AddonBpShelf, AddonBpShelfEntry, AddonSidebarEntry};
use irori_ui::i18n::t;
use irori_ui::state::AppState;
use irori_ui::toast;
use irori_ui::{Models, backend, models, run};
use serde_json::{Map, Value};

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

/// Build the JSON payload passed to [`invoke_slot_action`] for interactive
/// declarative buttons in non-game-page slots.
pub(crate) fn build_slot_action_params(
    slot: UiSlotKind,
    action_id: &str,
    game: Option<(&GameId, &str)>,
) -> Value {
    cache::build_slot_action_params(slot, action_id, game)
}

type ExtStateSnapshot = (bool, u64, Vec<String>, Vec<String>);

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
    pub(super) next_named_action_seq: u64,
    pub(super) named_action_cancels: HashMap<(UiSlotKind, String), (u64, CancellationToken)>,
}

impl Drop for SlotHostModel {
    fn drop(&mut self) {
        self.cancel_named_actions();
    }
}

impl SlotHostModel {
    fn bump(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        cx.notify();
    }

    fn cancel_named_actions(&mut self) {
        for (_, (_, token)) in self.named_action_cancels.drain() {
            token.cancel();
        }
    }

    pub(super) fn begin_named_action(
        &mut self,
        slot: UiSlotKind,
        scope_key: String,
    ) -> (u64, CancellationToken) {
        self.next_named_action_seq = self.next_named_action_seq.wrapping_add(1);
        let seq = self.next_named_action_seq;
        let cancel = CancellationToken::new();
        if let Some((_, prev)) = self
            .named_action_cancels
            .insert((slot, scope_key), (seq, cancel.clone()))
        {
            prev.cancel();
        }
        (seq, cancel)
    }

    pub(super) fn finish_named_action(&mut self, key: &(UiSlotKind, String), seq: u64) {
        if self
            .named_action_cancels
            .get(key)
            .is_some_and(|(stored_seq, _)| *stored_seq == seq)
        {
            self.named_action_cancels.remove(key);
        }
    }

    fn sync_ext_state(
        &mut self,
        next_ext: ExtStateSnapshot,
        mask: u8,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let changed = force || self.last_ext_state != next_ext;
        self.potential_mask = mask;
        if changed {
            self.last_ext_state = next_ext;
            self.cancel_named_actions();
            self.cache.invalidate_on_extension_toggle();
            self.bump(cx);
            cx.refresh_windows();
        }
    }

    fn has_potential_slot(&self, slot: impl std::borrow::Borrow<UiSlotKind>) -> bool {
        (self.potential_mask & slot_bit(slot.borrow())) != 0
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
        return (false, 0, Vec::new(), Vec::new());
    }
    let b = backend(cx);
    let enabled = b
        .ext_host
        .enabled_extensions_with(&b.settings.app().enabled_extensions);
    let auto_disabled = b.ext_host.auto_disabled_extensions();
    (
        b.ext_host.is_suppressed(),
        b.ext_host.extension_revision(),
        enabled,
        auto_disabled,
    )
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
        let key = WorkerKey::default_slot(id);
        for slot in [
            UiSlotKind::GameCardBadge,
            UiSlotKind::SidebarPage,
            UiSlotKind::BigpictureShelf,
            UiSlotKind::GamePageSection,
        ] {
            match b.ext_host.registered_ui_slot(&key, &slot.as_str()) {
                Some(true) => mask |= slot_bit(&slot),
                Some(false) => {}
                // Keep lazy consent discovery possible before registration.
                None => return ALL_SLOT_BITS,
            }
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
    if matches!(slot, UiSlotKind::Named { .. }) {
        return !is_ext_suppressed(cx)
            && cx.try_global::<AppState>().is_some()
            && has_potential_ui_slot_extensions(
                &backend(cx).ext_host,
                &backend(cx).settings.app().enabled_extensions,
            );
    }
    (compute_potential_slot_mask(cx) & slot_bit(&slot)) != 0
}

/// Recompute the cached O(1) potential-slot bitmask (call after out-of-band
/// extension registration, auto-disable changes, dev-session grants, or
/// `TrialRuntime` state transitions).
pub fn refresh_potential_slots(cx: &mut App) {
    desk_keys::restore_keys(cx);
    desk_policy::sync_published_data(cx);
    let Some(model) = cx.try_global::<SlotHostGlobal>().map(|g| g.model.clone()) else {
        return;
    };
    let (next_ext, mask) = (current_ext_state(cx), compute_potential_slot_mask(cx));
    model.update(cx, |m, cx| m.sync_ext_state(next_ext, mask, false, cx));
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
        next_named_action_seq: 0,
        named_action_cancels: HashMap::new(),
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
                    m.cancel_named_actions();
                    m.cache.invalidate(rev);
                    m.bump(cx);
                    cx.refresh_windows();
                }
            });
        }));
        let (set_e, m_set) = (models(cx).settings.clone(), model.clone());
        subs.push(cx.observe(&set_e, move |_, cx| {
            let (ext, mask) = (current_ext_state(cx), compute_potential_slot_mask(cx));
            m_set.update(cx, |m, cx| m.sync_ext_state(ext, mask, false, cx));
        }));
    }
    desk_keys::restore_keys(cx);
    desk_policy::sync_published_data(cx);
    cx.set_global(SlotHostGlobal {
        model: model.clone(),
        _subscriptions: subs,
    });
    model
}

/// Explicitly invalidate all cached declarative slots after an extension toggle.
pub fn invalidate_slots(cx: &mut App) {
    desk_policy::sync_published_data(cx);
    let model = install_slot_host(cx);
    let (next_ext, mask) = (current_ext_state(cx), compute_potential_slot_mask(cx));
    model.update(cx, |m, cx| m.sync_ext_state(next_ext, mask, true, cx));
}

/// Drop cached declarative UI slot outputs without notifying or tearing down
/// observers (used during tray hide and background memory reclamation).
pub fn clear_slot_cache(cx: &mut App) {
    if let Some(model) = cx.try_global::<SlotHostGlobal>().map(|g| g.model.clone()) {
        model.update(cx, |m, _| {
            m.cancel_named_actions();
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
            UiSlotKind::Named { ref slot_id } => {
                let mut payload = Map::new();
                payload.insert("slot".into(), Value::String(format!("slot:{slot_id}")));
                payload.insert("os".into(), Value::String(current_os_name().to_owned()));
                if let Some(game) = req.game {
                    payload.insert("runner".into(), Value::String(game.runner.id().to_owned()));
                    payload.insert("app_name".into(), Value::String(game.app_name.to_string()));
                    if let Some(title) = req.title {
                        payload.insert("title".into(), Value::String(title));
                    }
                }
                load_slots_for_kind(
                    host,
                    enabled,
                    req.slot.clone(),
                    Value::Object(payload),
                    cancel,
                )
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
    if !matches!(req.slot, UiSlotKind::Named { .. }) && (mask & slot_bit(&req.slot)) == 0 {
        return false;
    }
    let model = install_slot_host(cx);
    spawn_slot_fetch(model, req, scope_key, library_revision, cx)
}

fn refresh_slot_now(slot: UiSlotKind, game: Option<&GameId>, scope_key: &str, cx: &mut App) {
    install_slot_host(cx).update(cx, |m, cx| {
        m.cache.invalidate_slot(slot.clone(), scope_key);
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
    ensure_global_slot(UiSlotKind::SidebarPage, cx);
}

/// Prefetch `bigpicture_shelf` slot data off-thread.
pub fn ensure_bp_extension_shelves(cx: &mut App) {
    ensure_global_slot(UiSlotKind::BigpictureShelf, cx);
}

fn ensure_global_slot(slot: UiSlotKind, cx: &mut App) {
    let req = SlotFetchRequest {
        slot,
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
        if !matches!(slot, UiSlotKind::Named { .. }) && !model.has_potential_slot(&slot) {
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
    named_badge(id, "", cx)
}
pub fn named_badge(id: &GameId, name: &str, cx: &App) -> Vec<AnyElement> {
    if is_ext_suppressed(cx) {
        return Vec::new();
    }
    if let Some(surface) = name.strip_prefix("__game_fields__:") {
        return desk_policy::render_game_field_rows(id, surface, cx);
    }
    if let Some((source, key)) = name.split_once(':') {
        let (_, data) = crate::ext_collections::current_with_rev(cx);
        return data
            .iter()
            .find(|c| c.public && c.ext_id == source && c.id == key)
            .and_then(|c| c.values.get(&id.key()))
            .map(|value| {
                irori_ui::components::Pill::neutral(value.clone().into()).into_any_element()
            })
            .into_iter()
            .collect();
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
        .filter(|sec| name.is_empty() || sec.ext_id == name)
        .filter_map(|sec| {
            let widget = ui_slot_node_to_widget(&sec.node)?;
            Some(render_ext_slot_widget(&sec.ext_id, &widget, None, cx))
        })
        .collect()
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
                policy: irori_ui::ext_collections::SlotPolicy::Inherit,
                ext_id: sec.ext_id.clone(),
                title,
                render_page: Rc::new(move |_, cx| {
                    let (ext_id, title) = (id.clone(), label.clone());
                    cx.new(|cx| {
                        let model = install_slot_host(cx);
                        let _sub = cx.observe(&model, |_, _, cx| cx.notify());
                        let data = crate::ext_collections::ensure(cx);
                        cx.defer(crate::ext_collections::sync_registered_extensions);
                        SidebarSlotPageView {
                            bridge: None,
                            fields: Default::default(),
                            fields_rev: 0,
                            _data: cx.observe(&data, |_, _, cx| cx.notify()),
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

/// Render a targeted named extension slot (`slot:<slot_id>`) embedded in a v2
/// theme scene, performing an O(1) subscription check before scheduling IPC.
pub fn named_slot(
    provider: &str,
    slot_id: &str,
    game: Option<Arc<GameInfo>>,
    fallback_text: Option<&str>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let fallback = || match fallback_text {
        Some(text) if !text.is_empty() => muted_xs(text.to_owned(), cx).into_any_element(),
        _ => div().into_any_element(),
    };
    if is_ext_suppressed(cx) || cx.try_global::<AppState>().is_none() {
        return fallback();
    }
    if provider == "__bp_overlay__" {
        return desktop::render_bp_overlay_cards(game.as_ref(), cx);
    }
    let slot = UiSlotKind::Named {
        slot_id: slot_id.to_owned(),
    };
    if !backend(cx).ext_host.is_slot_subscribed(provider, &slot) {
        return fallback();
    }
    let game_meta = game.as_ref().map(|g| (g.id(), g.title.clone()));
    let game_id = game_meta.as_ref().map(|(id, _)| id);
    let scope_key = game_id.map_or_else(
        || provider.to_owned(),
        |id| format!("{provider}:{}", id.key()),
    );
    let Some(sections) = cached_or_fetch(slot.clone(), game_id, &scope_key, cx) else {
        return fallback();
    };
    sections
        .iter()
        .find(|sec| sec.ext_id == provider)
        .and_then(|sec| {
            let widget = ui_slot_node_to_widget(&sec.node)?;
            let cb = named_action::named_slot_action_handler(
                sec.ext_id.clone(),
                slot.clone(),
                scope_key.clone(),
                game_meta.clone(),
            );
            let widget_ns = format!("{}:{slot_id}", sec.ext_id);
            Some(render_ext_slot_widget(&widget_ns, &widget, Some(cb), cx))
        })
        .unwrap_or_else(fallback)
}

#[cfg(test)]
#[path = "slot_host_tests.rs"]
mod tests;
