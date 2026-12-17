//! Native 10-foot Mod Hub (`Overlay::ModStore`).
//!
//! Two-column frosted-glass console hub: visual installed-games rail on the left
//! (with installed-mod counts, search, and 250 ms debounced live preview) and a
//! two-column mod browser on the right (All, Installed, Workshop for Steam,
//! Thunderstore, GameBanana, Nexus, sort selector, pagination, quick install,
//! and 10-foot Mod Detail popup).

mod cards;
mod input;
mod rail;
mod render;
mod types;

pub(crate) use types::{
    InstalledModEntry, ModCardEntry, ModSourceTab, ModStoreFocus, next_sort, sort_label,
};

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, ScrollStrategy, SharedString, Task, UniformListScrollHandle, Window};
use irori_core::{AureliaUnavailable, GameId, GameInfo, Runner};
use irori_services::mod_store::{StoreModProviderKind, StoreModSort};
use irori_ui::i18n::t_args;
use irori_ui::models;

use super::mod_store_detail::ModDetailState;
use super::{BigPictureView, Overlay};
use crate::osk::OskState;

/// Pause before auto-loading mods while scrolling through the left Games rail.
pub(crate) const GAME_SWITCH_DEBOUNCE: Duration = Duration::from_millis(250);

/// Thin wrapper over [`UniformListScrollHandle`] preserving the 1-argument
/// `scroll_to_item(usize)` call sites in gamepad/OSK input handlers.
#[derive(Clone, Default)]
pub(crate) struct UniformScrollCompat(pub(super) UniformListScrollHandle);

impl UniformScrollCompat {
    pub(crate) fn new() -> Self {
        Self(UniformListScrollHandle::new())
    }

    pub(crate) fn scroll_to_item(&self, ix: usize) {
        self.0.scroll_to_item(ix, ScrollStrategy::Nearest);
    }
}

pub(crate) struct ModStoreState {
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
    pub(super) _task: Option<Task<()>>,
}

impl ModStoreState {
    /// Indices into `self.games` matching `self.game_query`.
    pub(crate) fn filtered_game_indices(&self) -> Vec<usize> {
        let needle = self.game_query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return (0..self.games.len()).collect();
        }
        self.games
            .iter()
            .enumerate()
            .filter(|(_, g)| g.title.to_ascii_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn current_game(&self) -> Option<&Arc<GameInfo>> {
        let visible = self.filtered_game_indices();
        let real_ix = *visible.get(self.game_ix).or_else(|| visible.first())?;
        self.games.get(real_ix)
    }

    pub(crate) fn is_current_game_steam(&self) -> bool {
        self.current_game()
            .is_some_and(|g| g.runner() == Runner::Steam)
    }

    /// Indices into `self.installed_items` matching `self.query` when `tab == Installed`.
    pub(crate) fn filtered_installed_indices(&self) -> Vec<usize> {
        let needle = self.query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return (0..self.installed_items.len()).collect();
        }
        self.installed_items
            .iter()
            .enumerate()
            .filter(|(_, m)| m.title().to_ascii_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    /// Filtered installed mods matching `self.query` when `tab == Installed`.
    pub(crate) fn filtered_installed(&self) -> Vec<InstalledModEntry> {
        self.filtered_installed_indices()
            .into_iter()
            .filter_map(|i| self.installed_items.get(i).cloned())
            .collect()
    }

    /// Total selectable slots in the right pane (catalog items + optional Load more, or installed items).
    pub(crate) fn right_item_count(&self) -> usize {
        if self.tab == ModSourceTab::Installed {
            let needle = self.query.trim();
            if needle.is_empty() {
                self.installed_items.len()
            } else {
                let needle = needle.to_ascii_lowercase();
                self.installed_items
                    .iter()
                    .filter(|m| m.title().to_ascii_lowercase().contains(&needle))
                    .count()
            }
        } else {
            self.items.len() + usize::from(self.has_more && !self.items.is_empty())
        }
    }

    pub(crate) fn is_load_more_ix(&self, ix: usize) -> bool {
        self.tab != ModSourceTab::Installed
            && self.has_more
            && !self.items.is_empty()
            && ix == self.items.len()
    }
}

enum ReloadResult {
    Catalog {
        items: Vec<ModCardEntry>,
        has_more: bool,
        next_cursor: Option<String>,
        append: bool,
    },
    Installed(Vec<InstalledModEntry>),
}

impl BigPictureView {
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
        games.sort_by(|a, b| {
            a.title
                .to_ascii_lowercase()
                .cmp(&b.title.to_ascii_lowercase())
        });

        let opened_from_menu = initial_game.is_none();
        let preferred_id = initial_game.or_else(|| self.last_mod_store_game.clone());
        let game_ix = preferred_id
            .as_ref()
            .and_then(|id| games.iter().position(|g| g.id() == *id))
            .unwrap_or(0);
        if let Some(g) = games.get(game_ix) {
            self.last_mod_store_game = Some(g.id());
        }
        let focus = if opened_from_menu {
            ModStoreFocus::Games
        } else {
            ModStoreFocus::Mods
        };

        let games_scroll = UniformScrollCompat::new();
        games_scroll.scroll_to_item(game_ix);

        self.mod_store = Some(ModStoreState {
            games,
            mod_counts: HashMap::new(),
            counts_gen: 0,
            game_ix,
            focus,
            opened_from_menu,
            game_query: String::new(),
            tab: ModSourceTab::All,
            sort: StoreModSort::Popular,
            query: String::new(),
            page: 1,
            has_more: false,
            next_workshop_cursor: None,
            loading_more: false,
            items: Vec::new(),
            installed_items: Vec::new(),
            ix: 0,
            loading: false,
            busy_id: None,
            error: None,
            aurelia_unavailable: false,
            detail: None,
            confirm_remove: None,
            confirm_remove_ix: 0,
            nexus_download: None,
            osk: None,
            osk_for_games: false,
            games_scroll,
            mods_scroll: UniformScrollCompat::new(),
            _counts_task: None,
            _debounce_task: None,
            _task: None,
        });
        self.overlay = Some(Overlay::ModStore);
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
            if let Ok(counts) = task.await {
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
                            cb.cmp(&ca).then_with(|| {
                                a.title
                                    .to_ascii_lowercase()
                                    .cmp(&b.title.to_ascii_lowercase())
                            })
                        });
                        if let Some(sel) = selected_id {
                            let visible = ms.filtered_game_indices();
                            if let Some(new_ix) = visible.iter().position(|&real_ix| {
                                ms.games.get(real_ix).is_some_and(|g| g.id() == sel)
                            }) {
                                ms.game_ix = new_ix;
                                ms.games_scroll.scroll_to_item(new_ix);
                            }
                        }
                    }
                    cx.notify();
                });
            }
        });
        if let Some(ms) = &mut self.mod_store {
            ms._counts_task = Some(handle);
        }
    }

    /// Schedule a debounced mod reload when stepping across games on the left rail.
    pub(super) fn schedule_mod_store_reload(&mut self, cx: &mut Context<Self>) {
        if let Some(ms) = &mut self.mod_store {
            if let Some(g) = ms.current_game() {
                let id = g.id();
                let is_steam = g.runner() == Runner::Steam;
                ms.tab = ms.tab.normalize_for_game(is_steam);
                self.last_mod_store_game = Some(id);
            }
            ms.ix = 0;
            ms.confirm_remove = None;
            ms.error = None;
            ms.loading = true;
            ms._task = None;
            let timer = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(GAME_SWITCH_DEBOUNCE).await;
                let _ = this.update(cx, |this, cx| {
                    if this.mod_store.is_some() {
                        this.reload_mod_store(cx);
                    }
                });
            });
            ms._debounce_task = Some(timer);
        }
    }

    pub(super) fn reload_mod_store(&mut self, cx: &mut Context<Self>) {
        if let Some(ms) = &mut self.mod_store {
            ms._debounce_task = None;
            if let Some(g) = ms.current_game() {
                let id = g.id();
                let is_steam = g.runner() == Runner::Steam;
                ms.tab = ms.tab.normalize_for_game(is_steam);
                self.last_mod_store_game = Some(id);
            }
            ms.page = 1;
            ms.has_more = false;
            ms.next_workshop_cursor = None;
            ms.loading_more = false;
            ms.confirm_remove = None;
        }
        self.fetch_mod_store_page(false, cx);
    }

    pub(super) fn load_more_mod_store(&mut self, cx: &mut Context<Self>) {
        let can_load = self.mod_store.as_ref().is_some_and(|ms| {
            ms.tab != ModSourceTab::Installed && ms.has_more && !ms.loading && !ms.loading_more
        });
        if !can_load {
            return;
        }
        if let Some(ms) = &mut self.mod_store {
            ms.page = ms.page.saturating_add(1);
            ms.loading_more = true;
        }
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
                    if let Ok(view) = b.mods(&id).await {
                        for entry in view.list.mods {
                            let icon = view.icons.get(&entry.id).cloned();
                            out.push(InstalledModEntry::Local {
                                entry: Box::new(entry),
                                icon,
                            });
                        }
                    }
                    if id.runner == Runner::Steam
                        && let Ok(ws_items) = b.workshop_subscribed(&id).await
                    {
                        for card in ws_items {
                            out.push(InstalledModEntry::Workshop(Box::new(card)));
                        }
                    }
                    Ok(ReloadResult::Installed(out))
                }
                ModSourceTab::Workshop => {
                    if id.runner != Runner::Steam {
                        return Ok(ReloadResult::Catalog {
                            items: Vec::new(),
                            has_more: false,
                            next_cursor: None,
                            append,
                        });
                    }
                    let cur = if append {
                        cursor.as_deref().unwrap_or("*")
                    } else {
                        "*"
                    };
                    let res = b.workshop_browse(&id, &query, sort, cur).await?;
                    let next_cursor = (!res.next_cursor.is_empty()).then_some(res.next_cursor);
                    let has_more = next_cursor.is_some() && !res.items.is_empty();
                    let items = res
                        .items
                        .into_iter()
                        .map(|c| ModCardEntry::Workshop(Box::new(c)))
                        .collect();
                    Ok(ReloadResult::Catalog {
                        items,
                        has_more,
                        next_cursor,
                        append,
                    })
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
                    Ok(ReloadResult::Catalog {
                        items,
                        has_more: res.has_more,
                        next_cursor: res.workshop_next_cursor,
                        append,
                    })
                }
            }
        });

        let ui_task = cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                let mut refresh_counts = false;
                if let Some(ms) = &mut this.mod_store {
                    match res {
                        Ok(ReloadResult::Catalog {
                            items,
                            has_more,
                            next_cursor,
                            append,
                        }) => {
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
                        Ok(ReloadResult::Installed(items)) => {
                            ms.installed_items = items;
                            ms.ix = ms.ix.min(ms.right_item_count().saturating_sub(1));
                            ms.error = None;
                            ms.aurelia_unavailable = false;
                            refresh_counts = true;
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

    pub(super) fn toggle_installed_mod(
        &mut self,
        entry: InstalledModEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self
            .mod_store
            .as_ref()
            .and_then(|ms| ms.current_game().map(|g| g.id()))
        else {
            return;
        };
        match entry {
            InstalledModEntry::Local { entry, .. } => {
                let mod_id = entry.id.clone();
                let next_enabled = !entry.enabled;
                let busy_key = format!("bp-inst-l-{mod_id}");
                if let Some(ms) = &mut self.mod_store {
                    ms.busy_id = Some(busy_key);
                }
                let b = irori_ui::backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.set_mod_enabled(&game_id, &mod_id, next_enabled).await
                });
                cx.spawn_in(window, async move |this, cx| {
                    let res = task.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let Some(ms) = &mut this.mod_store {
                            ms.busy_id = None;
                        }
                        match res {
                            Ok(()) => this.reload_mod_store(cx),
                            Err(e) => {
                                window.push_notification(
                                    Notification::error(format!("{e:#}")).title(entry.name),
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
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
        let Some(game_id) = self
            .mod_store
            .as_ref()
            .and_then(|ms| ms.current_game().map(|g| g.id()))
        else {
            return;
        };
        let entry_name = entry.title().to_string();
        let busy_key = entry.id();
        if let Some(ms) = &mut self.mod_store {
            ms.busy_id = Some(busy_key);
            ms.confirm_remove = None;
        }
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            match entry {
                InstalledModEntry::Local { entry, .. } => b.remove_mod(&game_id, &entry.id).await,
                InstalledModEntry::Workshop(card) => {
                    b.workshop_unsubscribe(&game_id, card.id).await
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(ms) = &mut this.mod_store {
                    ms.busy_id = None;
                }
                match res {
                    Ok(()) => {
                        this.refresh_mod_store_counts(cx);
                        window.push_notification(
                            Notification::success(t_args(
                                "bigpicture.mods.removed",
                                &[("name", entry_name.as_str())],
                            )),
                            cx,
                        );
                        this.reload_mod_store(cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}")).title(entry_name),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
