//! Native 10-foot Mod Hub (`Overlay::ModStore`).
//!
//! Two-column frosted-glass console hub: visual installed-games rail on the left
//! (with installed-mod counts, search, and 250 ms debounced live preview) and a
//! two-column mod browser on the right (All, Installed, Workshop for Steam,
//! Thunderstore, GameBanana, Nexus, sort selector, pagination, quick install,
//! and 10-foot Mod Detail popup).

mod advanced;
mod cards;
mod collections;
mod input;
mod ops;
mod rail;
mod render;
mod tools;
mod types;

pub use types::{InstalledModEntry, ModCardEntry, ModOverlaySheet, ModSourceTab, ModStoreFocus};
pub(crate) use types::{format_version, next_sort, push_stat_counts, sort_label};

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, ScrollStrategy, SharedString, Task, UniformListScrollHandle, Window};
use irori_core::{AureliaUnavailable, GameId, GameInfo, Runner};
use irori_services_mods::{ModsServiceExt as _, StoreModProviderKind, StoreModSort};
use irori_ui::i18n::t_args;
use irori_ui::models;

use crate::BpStoreView;
use crate::mod_store_detail::ModDetailState;
use irori_ui_bigpicture::Overlay;
use irori_ui_bigpicture::osk::OskState;

/// Pause before auto-loading mods while scrolling through the left Games rail.
pub(crate) const GAME_SWITCH_DEBOUNCE: Duration = Duration::from_millis(250);

/// Thin wrapper over [`UniformListScrollHandle`] preserving the 1-argument
/// `scroll_to_item(usize)` call sites in gamepad/OSK input handlers.
#[derive(Clone, Default)]
pub struct UniformScrollCompat(pub(super) UniformListScrollHandle);

impl UniformScrollCompat {
    pub(crate) fn new() -> Self {
        Self(UniformListScrollHandle::new())
    }

    pub(crate) fn scroll_to_item(&self, ix: usize) {
        self.0.scroll_to_item(ix, ScrollStrategy::Nearest);
    }
}

#[derive(Default)]
pub struct ModStoreState {
    pub games: Vec<Arc<GameInfo>>,
    pub mod_counts: HashMap<GameId, usize>,
    pub counts_gen: u64,
    pub game_ix: usize,
    pub focus: ModStoreFocus,
    pub opened_from_menu: bool,
    pub game_query: String,
    pub tab: ModSourceTab,
    pub sort: StoreModSort,
    pub query: String,
    pub page: u32,
    pub has_more: bool,
    pub next_workshop_cursor: Option<String>,
    pub loading_more: bool,
    pub items: Vec<ModCardEntry>,
    pub installed_items: Vec<InstalledModEntry>,
    pub mods_view: Option<irori_services_mods::ModsView>,
    pub updates: HashMap<String, irori_services_mods::StoreModUpdateInfo>,
    pub checking_updates: bool,
    pub sorting_loot: bool,
    pub collections: Vec<irori_services_mods::CollectionSummary>,
    pub nexus_is_premium: bool,
    pub sheet: Option<ModOverlaySheet>,
    pub tool_prefix_status: HashMap<String, irori_services_mods::ModToolPrefixStatus>,
    pub checking_tool_id: Option<String>,
    pub tool_output: Option<(String, usize)>,
    pub ix: usize,
    pub loading: bool,
    pub busy_id: Option<String>,
    pub error: Option<SharedString>,
    pub aurelia_unavailable: bool,
    pub detail: Option<ModDetailState>,
    pub confirm_remove: Option<InstalledModEntry>,
    pub confirm_remove_ix: usize,
    pub nexus_download: Option<(String, u8)>,
    pub osk: Option<OskState>,
    pub osk_for_games: bool,
    pub games_scroll: UniformScrollCompat,
    pub mods_scroll: UniformScrollCompat,
    pub(super) _counts_task: Option<Task<()>>,
    pub(super) _debounce_task: Option<Task<()>>,
    pub(super) _events_task: Option<Task<()>>,
    pub(super) _task: Option<Task<()>>,
}

fn filter_indices<T>(items: &[T], query: &str, name: impl Fn(&T) -> &str) -> Vec<usize> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return (0..items.len()).collect();
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| name(item).to_ascii_lowercase().contains(&needle))
        .map(|(i, _)| i)
        .collect()
}

fn cmp_title(a: &GameInfo, b: &GameInfo) -> std::cmp::Ordering {
    a.title
        .to_ascii_lowercase()
        .cmp(&b.title.to_ascii_lowercase())
}

impl ModStoreState {
    pub fn clear_tasks(&mut self) {
        self._task = None;
        self._debounce_task = None;
    }

    pub fn filtered_game_indices(&self) -> Vec<usize> {
        filter_indices(&self.games, &self.game_query, |g| &g.title)
    }

    pub fn current_game(&self) -> Option<&Arc<GameInfo>> {
        let visible = self.filtered_game_indices();
        let real_ix = *visible.get(self.game_ix).or_else(|| visible.first())?;
        self.games.get(real_ix)
    }

    pub fn is_current_game_steam(&self) -> bool {
        self.current_game()
            .is_some_and(|g| g.runner() == Runner::Steam)
    }

    pub(crate) fn filtered_installed_indices(&self) -> Vec<usize> {
        filter_indices(&self.installed_items, &self.query, InstalledModEntry::title)
    }

    pub(crate) fn right_item_count(&self) -> usize {
        if self.tab == ModSourceTab::Installed {
            self.filtered_installed_indices().len()
        } else if self.tab == ModSourceTab::Collections {
            self.collections.len()
        } else {
            self.items.len() + usize::from(self.has_more && !self.items.is_empty())
        }
    }

    pub fn is_load_more_ix(&self, ix: usize) -> bool {
        !matches!(
            self.tab,
            ModSourceTab::Installed | ModSourceTab::Collections
        ) && self.has_more
            && !self.items.is_empty()
            && ix == self.items.len()
    }
}

enum ReloadResult {
    Catalog(Vec<ModCardEntry>, bool, Option<String>),
    Installed(
        Vec<InstalledModEntry>,
        Option<Box<irori_services_mods::ModsView>>,
    ),
    Collections(Vec<irori_services_mods::CollectionSummary>, bool),
}

impl BpStoreView {
    pub(super) fn with_mod_store(&mut self, f: impl FnOnce(&mut ModStoreState)) {
        if let Some(ms) = &mut self.mod_store {
            f(ms);
        }
    }

    pub(super) fn current_mod_game_id(&self) -> Option<GameId> {
        self.mod_store
            .as_ref()
            .and_then(|ms| ms.current_game().map(|g| g.id()))
    }

    pub(crate) fn open_mod_store(&mut self, initial_game: Option<GameId>, cx: &mut Context<Self>) {
        let mut games: Vec<Arc<GameInfo>> = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| {
                g.is_installed
                    && !g.is_dlc
                    && g.browser_url.is_none()
                    && !matches!(g.runner(), Runner::Emulation)
            })
            .cloned()
            .collect();
        games.sort_by(|a, b| cmp_title(a, b));

        let opened_from_menu = initial_game.is_none();
        let preferred_id = initial_game.or_else(|| self.last_mod_store_game.clone());
        let game_ix = preferred_id
            .as_ref()
            .and_then(|id| games.iter().position(|g| g.id() == *id))
            .unwrap_or(0);
        if let Some(g) = games.get(game_ix) {
            self.last_mod_store_game = Some(g.id());
        }
        let games_scroll = UniformScrollCompat::new();
        games_scroll.scroll_to_item(game_ix);

        self.mod_store = Some(ModStoreState {
            games,
            game_ix,
            focus: if opened_from_menu {
                ModStoreFocus::Games
            } else {
                ModStoreFocus::Mods
            },
            opened_from_menu,
            page: 1,
            games_scroll,
            ..Default::default()
        });
        self.set_overlay(Some(Overlay::ModStore), cx);
        self.spawn_mod_store_events(cx);
        self.refresh_mod_store_counts_inner(true, cx);
        self.reload_mod_store(cx);
        cx.notify();
    }

    pub(crate) fn refresh_mod_store_counts(&mut self, cx: &mut Context<Self>) {
        self.refresh_mod_store_counts_inner(false, cx);
    }

    fn refresh_mod_store_counts_inner(&mut self, resort_games: bool, cx: &mut Context<Self>) {
        let Some(ms) = &mut self.mod_store else {
            return;
        };
        ms.counts_gen = ms.counts_gen.wrapping_add(1);
        let generation = ms.counts_gen;
        let games = ms.games.clone();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            let worker = b.clone();
            b.spawn_blocking(move || worker.installed_mod_counts(&games))
                .await
                .map_err(anyhow::Error::from)
        });
        let handle = cx.spawn(async move |this, cx| {
            let Ok(counts) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let Some(ms) = &mut this.mod_store else {
                    return;
                };
                if ms.counts_gen != generation {
                    return;
                }
                let selected_id = ms.current_game().map(|g| g.id());
                ms.mod_counts = counts;
                if resort_games {
                    ms.games.sort_by(|a, b| {
                        let ca = ms.mod_counts.get(&a.id()).copied().unwrap_or(0) > 0;
                        let cb = ms.mod_counts.get(&b.id()).copied().unwrap_or(0) > 0;
                        cb.cmp(&ca).then_with(|| cmp_title(a, b))
                    });
                    if let Some(sel) = selected_id
                        && let Some(new_ix) = ms
                            .filtered_game_indices()
                            .iter()
                            .position(|&ix| ms.games.get(ix).is_some_and(|g| g.id() == sel))
                    {
                        ms.game_ix = new_ix;
                        ms.games_scroll.scroll_to_item(new_ix);
                    }
                }
                cx.notify();
            });
        });
        self.with_mod_store(|ms| ms._counts_task = Some(handle));
    }

    fn sync_current_mod_game(&mut self) {
        if let Some(ms) = &mut self.mod_store
            && let Some(g) = ms.current_game()
        {
            let id = g.id();
            ms.tab = ms.tab.normalize_for_game(g.runner() == Runner::Steam);
            self.last_mod_store_game = Some(id);
        }
    }

    pub(super) fn schedule_mod_store_reload(&mut self, cx: &mut Context<Self>) {
        self.sync_current_mod_game();
        let handle = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(GAME_SWITCH_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                if this.mod_store.is_some() {
                    this.reload_mod_store(cx);
                }
            });
        });
        self.with_mod_store(|ms| {
            ms.ix = 0;
            ms.confirm_remove = None;
            ms.sheet = None;
            ms.updates.clear();
            ms.tool_prefix_status.clear();
            ms.tool_output = None;
            ms.error = None;
            ms.loading = true;
            ms._task = None;
            ms._debounce_task = Some(handle);
        });
    }

    pub(super) fn reload_mod_store(&mut self, cx: &mut Context<Self>) {
        self.sync_current_mod_game();
        self.with_mod_store(|ms| {
            ms._debounce_task = None;
            ms.page = 1;
            ms.has_more = false;
            ms.next_workshop_cursor = None;
            ms.loading_more = false;
            ms.confirm_remove = None;
        });
        self.fetch_mod_store_page(false, cx);
    }

    pub(super) fn load_more_mod_store(&mut self, cx: &mut Context<Self>) {
        let Some(ms) = self.mod_store.as_mut().filter(|ms| {
            !matches!(ms.tab, ModSourceTab::Installed | ModSourceTab::Collections)
                && ms.has_more
                && !ms.loading
                && !ms.loading_more
        }) else {
            return;
        };
        ms.page = ms.page.saturating_add(1);
        ms.loading_more = true;
        self.fetch_mod_store_page(true, cx);
        cx.notify();
    }

    fn fetch_mod_store_page(&mut self, append: bool, cx: &mut Context<Self>) {
        let Some((id, tab, sort, query, page, cursor)) = self.mod_store.as_ref().and_then(|s| {
            s.current_game().map(|g| {
                (
                    g.id(),
                    s.tab,
                    s.sort,
                    s.query.clone(),
                    s.page,
                    s.next_workshop_cursor.clone(),
                )
            })
        }) else {
            if let Some(ms) = &mut self.mod_store {
                ms.loading = false;
                ms.loading_more = false;
                ms.items.clear();
                ms.installed_items.clear();
            }
            return;
        };

        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            match tab {
                ModSourceTab::Installed => {
                    let mut out = Vec::new();
                    let mods_view = b.mods(&id).await.ok();
                    if let Some(view) = &mods_view {
                        out.extend(view.list.mods.iter().cloned().map(|entry| {
                            let icon = view.icons.get(&entry.id).cloned();
                            InstalledModEntry::Local {
                                entry: Box::new(entry),
                                icon,
                            }
                        }));
                    }
                    if id.runner == Runner::Steam
                        && let Ok(ws) = b.workshop_subscribed(&id).await
                    {
                        out.extend(
                            ws.into_iter()
                                .map(|c| InstalledModEntry::Workshop(Box::new(c))),
                        );
                    }
                    Ok(ReloadResult::Installed(out, mods_view.map(Box::new)))
                }
                ModSourceTab::Collections => {
                    let is_premium = b.nexus_user().await.is_some_and(|u| u.is_premium);
                    let page = b
                        .search_collections(
                            &id,
                            &query,
                            irori_services_mods::CollectionSort::Endorsements,
                            false,
                            0,
                        )
                        .await?;
                    Ok(ReloadResult::Collections(page.items, is_premium))
                }
                ModSourceTab::Workshop => {
                    if id.runner != Runner::Steam {
                        return Ok(ReloadResult::Catalog(Vec::new(), false, None));
                    }
                    let cur = if append {
                        cursor.as_deref().unwrap_or("*")
                    } else {
                        "*"
                    };
                    let res = b.workshop_browse(&id, &query, sort, cur).await?;
                    let next = (!res.next_cursor.is_empty()).then_some(res.next_cursor);
                    let more = next.is_some() && !res.items.is_empty();
                    let items = res
                        .items
                        .into_iter()
                        .map(|c| ModCardEntry::Workshop(Box::new(c)))
                        .collect();
                    Ok(ReloadResult::Catalog(items, more, next))
                }
                other => {
                    let provider = match other {
                        ModSourceTab::Thunderstore => StoreModProviderKind::Thunderstore,
                        ModSourceTab::GameBanana => StoreModProviderKind::GameBanana,
                        ModSourceTab::Nexus => StoreModProviderKind::Nexus,
                        _ => StoreModProviderKind::All,
                    };
                    let ws_cur = if append { cursor.as_deref() } else { None };
                    let res = b
                        .mod_store_search(&id, &query, provider, sort, page, ws_cur)
                        .await?;
                    let items = res
                        .cards
                        .into_iter()
                        .map(|c| ModCardEntry::Store(Box::new(c)))
                        .collect();
                    Ok(ReloadResult::Catalog(
                        items,
                        res.has_more,
                        res.workshop_next_cursor,
                    ))
                }
            }
        });

        let ui_task = cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                let mut refresh_counts = false;
                if let Some(ms) = &mut this.mod_store {
                    match res {
                        Ok(ReloadResult::Catalog(items, has_more, next_cursor)) => {
                            if append {
                                ms.items.extend(items);
                            } else {
                                ms.items = items;
                                ms.ix = 0;
                                ms.mods_scroll.scroll_to_item(0);
                            }
                            ms.has_more = has_more;
                            ms.next_workshop_cursor = next_cursor;
                            ms.error = None;
                            ms.aurelia_unavailable = false;
                        }
                        Ok(ReloadResult::Installed(items, view)) => {
                            ms.installed_items = items;
                            ms.mods_view = view.map(|v| *v);
                            ms.ix = ms.ix.min(ms.right_item_count().saturating_sub(1));
                            ms.error = None;
                            ms.aurelia_unavailable = false;
                            refresh_counts = true;
                        }
                        Ok(ReloadResult::Collections(items, is_premium)) => {
                            ms.collections = items;
                            ms.nexus_is_premium = is_premium;
                            ms.ix = 0;
                            ms.mods_scroll.scroll_to_item(0);
                            ms.has_more = false;
                            ms.error = None;
                            ms.aurelia_unavailable = false;
                        }
                        Err(e) => {
                            if !append {
                                ms.items.clear();
                                ms.ix = 0;
                            }
                            ms.has_more = false;
                            if ms.tab == ModSourceTab::Workshop && AureliaUnavailable::is(&e) {
                                ms.aurelia_unavailable = true;
                                ms.error = None;
                            } else {
                                ms.aurelia_unavailable = false;
                                ms.error = Some(SharedString::from(format!("{e:#}")));
                            }
                        }
                    }
                    ms.loading = false;
                    ms.loading_more = false;
                }
                if refresh_counts {
                    this.refresh_mod_store_counts(cx);
                }
                cx.notify();
            });
        });

        if let Some(ms) = &mut self.mod_store {
            if !append {
                ms.loading = true;
                ms.error = None;
                ms.aurelia_unavailable = false;
            }
            ms._task = Some(ui_task);
        }
    }

    fn spawn_mod_mutation(
        &mut self,
        busy_key: String,
        title: String,
        success_notice: Option<SharedString>,
        task: irori_ui::BackendTask<anyhow::Result<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_mod_store(|ms| ms.busy_id = Some(busy_key));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.with_mod_store(|ms| ms.busy_id = None);
                match res {
                    Ok(()) => {
                        if let Some(msg) = success_notice {
                            this.refresh_mod_store_counts(cx);
                            window.push_notification(Notification::success(msg), cx);
                        }
                        this.reload_mod_store(cx);
                    }
                    Err(e) => window
                        .push_notification(Notification::error(format!("{e:#}")).title(title), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_installed_mod(
        &mut self,
        entry: InstalledModEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        match entry {
            InstalledModEntry::Local { entry, .. } => {
                let (mod_id, next_enabled) = (entry.id.clone(), !entry.enabled);
                let b = irori_ui::backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.set_mod_enabled(&game_id, &mod_id, next_enabled).await
                });
                self.spawn_mod_mutation(
                    format!("bp-inst-l-{}", entry.id),
                    entry.name,
                    None,
                    task,
                    window,
                    cx,
                );
            }
            InstalledModEntry::Workshop(card) => {
                self.open_mod_detail(ModCardEntry::Workshop(card), cx);
            }
        }
    }

    pub(super) fn remove_installed_mod(
        &mut self,
        entry: InstalledModEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        let entry_name = entry.title().to_string();
        let busy_key = entry.id();
        self.with_mod_store(|ms| ms.confirm_remove = None);
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            match entry {
                InstalledModEntry::Local { entry, .. } => b.remove_mod(&game_id, &entry.id).await,
                InstalledModEntry::Workshop(card) => {
                    b.workshop_unsubscribe(&game_id, card.id).await
                }
            }
        });
        let msg = t_args("bigpicture.mods.removed", &[("name", entry_name.as_str())]);
        self.spawn_mod_mutation(busy_key, entry_name, Some(msg), task, window, cx);
    }
}
