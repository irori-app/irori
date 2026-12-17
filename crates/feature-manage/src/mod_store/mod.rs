//! Unified PC Mod Store (`Stores > Mods`): browse and 1-click download mods
//! from Thunderstore, GameBanana, and Nexus Mods, manage profiles & load order,
//! resolve per-file conflicts, and visually edit mod config files.

mod catalog;
mod config;
mod detail_page;
mod fomod;
mod game_rail;
mod hero;
mod installed;
mod nexus_connect;
mod nexus_window;
pub use nexus_window::open_nexus_companion;
mod scope;
mod ui;

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Task, UniformListScrollHandle, Window, div,
};
use irori_core::{AureliaAuthRequired, AureliaUnavailable, Event, GameId, GameInfo, Runner};
use irori_services::{
    ModConfigDocument, ModConfigFileSummary, ModProgress, ModStoreAction, ModStoreCard,
    ModStoreSearchPage, ModsView, StoreInstallOutcome, StoreModProviderKind, StoreModSort,
    StoreModUpdateInfo, StoreNexusUser,
};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::focus_zones::{ZoneSlot, register_zone};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models, run};
use scope::GameScope;

use crate::common::notify_success;

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ModStoreSubView {
    #[default]
    Catalog,
    Installed,
    Config,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum WorkshopScope {
    #[default]
    Browse,
    Subscribed,
}

pub(super) enum CatalogLoad {
    Idle,
    Loading,
    Ready(ModStoreSearchPage),
    AureliaUnavailable,
    Failed {
        message: SharedString,
        auth_required: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CatalogViewMode {
    #[default]
    Grid,
    List,
}

pub(crate) struct ModStoreSection {
    scope: GameScope,
    games: Vec<Arc<GameInfo>>,
    game_mod_counts: HashMap<GameId, usize>,
    game_update_counts: HashMap<GameId, usize>,
    sorted_rail_games: Rc<Vec<(Arc<GameInfo>, usize)>>,
    game_filter: String,
    game_filter_input: Entity<InputState>,
    selected_game: Option<GameId>,
    sub_view: ModStoreSubView,
    view_mode: CatalogViewMode,
    provider: StoreModProviderKind,
    workshop_scope: WorkshopScope,
    workshop_next_cursor: Option<String>,
    aurelia_enabled: bool,
    sort: StoreModSort,
    selected_category: Option<String>,
    page: u32,
    query: String,
    search_input: Entity<InputState>,
    catalog: CatalogLoad,
    pub(super) cached_catalog_categories: Rc<Vec<String>>,
    pub(super) cached_filtered_cards: Rc<Vec<ModStoreCard>>,
    detail_page: Option<detail_page::ModDetailState>,
    loading_more: bool,
    downloading_card_id: Option<String>,
    waiting_nxm: Option<(String, String)>,
    nexus_download_progress: Option<nexus_window::NexusDownloadStatus>,
    nexus_user: Option<StoreNexusUser>,
    mods_view: Option<ModsView>,
    updates: HashMap<String, StoreModUpdateInfo>,
    checking_updates: bool,
    expanded_conflict_mod: Option<String>,
    expanded_mod_files: Vec<String>,
    new_profile_input: Entity<InputState>,
    show_new_profile: bool,
    // Config editor state
    config_files: Vec<ModConfigFileSummary>,
    selected_config: Option<PathBuf>,
    config_doc: Option<ModConfigDocument>,
    config_raw_mode: bool,
    config_raw_dirty: bool,
    config_search: Entity<InputState>,
    config_raw_input: Entity<EditorState>,
    config_entry_inputs: HashMap<(String, String), Entity<InputState>>,
    config_entry_subs: Vec<Subscription>,
    catalog_scroll: UniformListScrollHandle,
    rail_scroll: UniformListScrollHandle,
    images: Entity<LruImageCache>,
    rail_images: Entity<LruImageCache>,
    mod_counts_gen: u64,
    catalog_gen: u64,
    detail_gen: u64,
    installed_gen: u64,
    pub(super) configs_gen: u64,
    user_picked_game: bool,
    focus_handle: FocusHandle,
    _search_debounce: Option<Task<()>>,
    _events: Task<()>,
    _subs: Vec<Subscription>,
}

impl ModStoreSection {
    pub(crate) fn new(
        initial_game: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.mod_store.search_placeholder"))
        });
        let game_filter_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("manage.mod_store.filter_games")));
        let new_profile_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.mod_store.profile_name_placeholder"))
        });
        let config_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.mod_store.config.search_placeholder"))
        });
        let config_raw_input = cx.new(|cx| EditorState::new(window, cx).soft_wrap(true));

        let (initial_scope, games) = match &initial_game {
            Some(id) => {
                let installed = backend(cx).moddable_games(true);
                if installed.iter().any(|g| g.id() == *id) {
                    (GameScope::InstalledOnly, installed)
                } else {
                    (GameScope::AllGames, backend(cx).moddable_games(false))
                }
            }
            None => (GameScope::InstalledOnly, backend(cx).moddable_games(true)),
        };
        let user_picked_game = initial_game.is_some();
        let selected_game = initial_game.or_else(|| {
            let mut sorted: Vec<&Arc<GameInfo>> = games.iter().collect();
            irori_core::util::sort_by(&mut sorted, |a, b| {
                b.is_installed
                    .cmp(&a.is_installed)
                    .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            });
            sorted.first().map(|g| g.id())
        });

        let m = models(cx).clone();
        let art = art_store(cx);
        let aurelia_enabled = m.settings.read(cx).app.steam_use_aurelia;
        let subs = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                let enabled = settings.read(cx).app.steam_use_aurelia;
                if enabled != this.aurelia_enabled {
                    this.aurelia_enabled = enabled;
                    let is_steam = this
                        .selected_game
                        .as_ref()
                        .is_some_and(|id| id.runner == Runner::Steam);
                    if is_steam
                        && matches!(
                            this.provider,
                            StoreModProviderKind::All | StoreModProviderKind::SteamWorkshop
                        )
                    {
                        this.load_catalog(1, false, window, cx);
                    } else {
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&game_filter_input, |this, state, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    let q = state.read(cx).value().to_string();
                    if q != this.game_filter {
                        this.game_filter = q;
                        this.rebuild_rail_games();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe_in(
                &search_input,
                window,
                |this, state, e: &InputEvent, w, cx| match e {
                    InputEvent::Change => {
                        let q = state.read(cx).value().to_string();
                        if q != this.query {
                            this.query = q;
                            this.selected_category = None;
                            this.schedule_search(w, cx);
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        this.query = state.read(cx).value().to_string();
                        this.selected_category = None;
                        this.load_catalog(1, false, w, cx);
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &new_profile_input,
                window,
                |this, _, e: &InputEvent, w, cx| {
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        this.create_profile_from_input(w, cx);
                    }
                },
            ),
            cx.subscribe(&config_search, |_, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&config_raw_input, |this, state, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    let dirty = this.config_doc.as_ref().is_some_and(|doc| {
                        state.read(cx).value().as_ref() != doc.raw_text.as_str()
                    });
                    if dirty != this.config_raw_dirty {
                        this.config_raw_dirty = dirty;
                        cx.notify();
                    }
                }
            }),
            cx.observe_in(&m.library, window, |this, _, w, cx| {
                this.refresh_games(w, cx);
            }),
            cx.observe(&m.statuses, |_, _, cx| cx.notify()),
        ];

        let mut rx = backend(cx).subscribe();
        let events = cx.spawn_in(window, async move |this, cx| {
            loop {
                match rx.recv().await {
                    Ok(Event::ModsChanged(changed)) => {
                        let _ = this.update_in(cx, |this, w, cx| {
                            this.game_update_counts.remove(&changed);
                            this.sync_game_mod_counts(w, cx);
                            if this.selected_game.as_ref() == Some(&changed) {
                                this.waiting_nxm = None;
                                this.nexus_download_progress = None;
                                this.load_installed(w, cx);
                                if matches!(
                                    this.sub_view,
                                    ModStoreSubView::Config | ModStoreSubView::Installed
                                ) || this.detail_page.is_some()
                                {
                                    this.load_configs(w, cx);
                                } else {
                                    this.clear_config_state();
                                }
                            }
                        });
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
            }
        });

        let mut this = Self {
            scope: initial_scope,
            games,
            game_mod_counts: HashMap::new(),
            game_update_counts: HashMap::new(),
            sorted_rail_games: Rc::new(Vec::new()),
            game_filter: String::new(),
            game_filter_input,
            selected_game,
            sub_view: ModStoreSubView::Catalog,
            view_mode: CatalogViewMode::Grid,
            provider: StoreModProviderKind::All,
            workshop_scope: WorkshopScope::Browse,
            workshop_next_cursor: None,
            aurelia_enabled,
            sort: StoreModSort::Popular,
            selected_category: None,
            page: 1,
            query: String::new(),
            search_input,
            catalog: CatalogLoad::Idle,
            cached_catalog_categories: Rc::default(),
            cached_filtered_cards: Rc::default(),
            detail_page: None,
            loading_more: false,
            downloading_card_id: None,
            waiting_nxm: None,
            nexus_download_progress: None,
            nexus_user: None,
            mods_view: None,
            updates: HashMap::new(),
            checking_updates: false,
            expanded_conflict_mod: None,
            expanded_mod_files: Vec::new(),
            new_profile_input,
            show_new_profile: false,
            config_files: Vec::new(),
            selected_config: None,
            config_doc: None,
            config_raw_mode: false,
            config_raw_dirty: false,
            config_search,
            config_raw_input,
            config_entry_inputs: HashMap::new(),
            config_entry_subs: Vec::new(),
            catalog_scroll: UniformListScrollHandle::new(),
            rail_scroll: UniformListScrollHandle::new(),
            images: LruImageCache::with_budget(48, STORES_IMAGE_BUDGET_BYTES, cx),
            rail_images: LruImageCache::with_budget(24, 3 * 1024 * 1024, cx),
            mod_counts_gen: 0,
            catalog_gen: 0,
            detail_gen: 0,
            installed_gen: 0,
            configs_gen: 0,
            user_picked_game,
            focus_handle: cx.focus_handle(),
            _search_debounce: None,
            _events: events,
            _subs: subs,
        };
        this.rebuild_rail_games();
        this.load_nexus_user(window, cx);
        this.sync_game_mod_counts(window, cx);
        if this.selected_game.is_some() {
            this.load_installed(window, cx);
            this.load_catalog(1, false, window, cx);
        }
        this
    }

    pub(crate) fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.rail_images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.clear_config_state();
    }

    pub(crate) fn select_game(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        self.select_game_internal(id, true, window, cx);
    }

    fn select_game_internal(
        &mut self,
        id: GameId,
        explicit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if explicit {
            self.user_picked_game = true;
        }
        if !self.games.iter().any(|g| g.id() == id) {
            self.scope = GameScope::AllGames;
            self.games = backend(cx).moddable_games(false);
            self.rebuild_rail_games();
            self.sync_game_mod_counts(window, cx);
        }
        if self.selected_game.as_ref() == Some(&id) && !matches!(self.catalog, CatalogLoad::Idle) {
            if self.detail_page.take().is_some() {
                cx.notify();
            }
            return;
        }
        self.selected_game = Some(id.clone());
        self.detail_page = None;
        self.selected_category = None;
        self.mods_view = None;
        self._search_debounce = None;
        self.workshop_next_cursor = None;
        if self.provider == StoreModProviderKind::SteamWorkshop && id.runner != Runner::Steam {
            self.provider = StoreModProviderKind::All;
            self.workshop_scope = WorkshopScope::Browse;
        }
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.updates.clear();
        self.expanded_conflict_mod = None;
        self.expanded_mod_files.clear();
        self.clear_config_state();
        self.load_installed(window, cx);
        if matches!(
            self.sub_view,
            ModStoreSubView::Config | ModStoreSubView::Installed
        ) {
            self.load_configs(window, cx);
        }
        if self.sub_view == ModStoreSubView::Catalog {
            self.load_catalog(1, false, window, cx);
        } else {
            self.catalog_gen = self.catalog_gen.wrapping_add(1);
            self.catalog = CatalogLoad::Idle;
        }
        cx.notify();
    }

    pub(super) fn is_selected_running(&self, cx: &App) -> bool {
        self.selected_game
            .as_ref()
            .is_some_and(|id| backend(cx).is_running(id))
    }

    fn load_nexus_user(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx).clone();
        let task = irori_ui::state::run_infallible(cx, async move { b.nexus_user().await });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(user) = task.await {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.nexus_user = user;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn apply_quick_query(
        &mut self,
        next_query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = next_query.to_string();
        if self.query.eq_ignore_ascii_case(&next) {
            return;
        }
        self._search_debounce = None;
        self.query = next.clone();
        self.search_input.update(cx, |input, cx| {
            input.set_value(next, window, cx);
        });
        self.load_catalog(1, false, window, cx);
    }

    fn schedule_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.load_catalog(1, false, w, cx);
            });
        });
        self._search_debounce = Some(task);
    }

    pub(super) fn load_catalog(
        &mut self,
        page: u32,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_game.clone() else {
            self.catalog = CatalogLoad::Idle;
            cx.notify();
            return;
        };
        let provider = self.provider;
        let workshop_scope = self.workshop_scope;
        if provider == StoreModProviderKind::SteamWorkshop
            && !backend(cx).supports_steam_workshop(&id, false)
        {
            self.catalog_gen = self.catalog_gen.wrapping_add(1);
            self.loading_more = false;
            self.workshop_next_cursor = None;
            self.catalog = CatalogLoad::AureliaUnavailable;
            self.rebuild_catalog_cache();
            cx.notify();
            return;
        }
        self.catalog_gen = self.catalog_gen.wrapping_add(1);
        let generation = self.catalog_gen;
        let workshop_cursor = if append {
            self.loading_more = true;
            self.workshop_next_cursor.clone()
        } else {
            self.catalog = CatalogLoad::Loading;
            self.workshop_next_cursor = None;
            self.rebuild_catalog_cache();
            self.page = 1;
            None
        };
        cx.notify();
        let b = backend(cx).clone();
        let query = self.query.clone();
        let sort = self.sort;
        let task = run(cx, async move {
            if provider == StoreModProviderKind::SteamWorkshop
                && workshop_scope == WorkshopScope::Subscribed
            {
                let items = b.workshop_subscribed(&id).await?;
                let fallback_app_id = id.app_name.parse::<u32>().unwrap_or(0);
                let needle = query.trim().to_ascii_lowercase();
                let mut cards: Vec<ModStoreCard> = items
                    .into_iter()
                    .map(|c| c.into_store_card(fallback_app_id))
                    .filter(|c| {
                        needle.is_empty()
                            || c.name.to_ascii_lowercase().contains(&needle)
                            || c.author.to_ascii_lowercase().contains(&needle)
                            || c.summary.to_ascii_lowercase().contains(&needle)
                            || c.categories
                                .iter()
                                .any(|t| t.to_ascii_lowercase().contains(&needle))
                    })
                    .collect();
                match sort {
                    StoreModSort::Popular | StoreModSort::Downloads => {
                        irori_core::util::sort_by_key(&mut cards, |c| {
                            std::cmp::Reverse(c.downloads)
                        });
                    }
                    StoreModSort::Endorsements => {
                        irori_core::util::sort_by_key(&mut cards, |c| std::cmp::Reverse(c.likes));
                    }
                    StoreModSort::Updated => {}
                }
                let total = cards.len();
                return Ok(ModStoreSearchPage {
                    cards,
                    total,
                    has_more: false,
                    ..ModStoreSearchPage::default()
                });
            }
            b.mod_store_search(&id, &query, provider, sort, page, workshop_cursor.as_deref())
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.catalog_gen != generation {
                    return;
                }
                this.loading_more = false;
                match res {
                    Ok(mut next) => {
                        this.page = page;
                        this.workshop_next_cursor = next.workshop_next_cursor.clone();
                        if append
                            && let CatalogLoad::Ready(mut existing) =
                                std::mem::replace(&mut this.catalog, CatalogLoad::Idle)
                        {
                            existing.cards.append(&mut next.cards);
                            existing.has_more = next.has_more;
                            existing.total = next.total.max(existing.total);
                            existing.workshop_next_cursor = next.workshop_next_cursor;
                            this.catalog = CatalogLoad::Ready(existing);
                        } else {
                            this.catalog = CatalogLoad::Ready(next);
                        }
                        this.rebuild_catalog_cache();
                    }
                    Err(e) => {
                        if !append {
                            if provider == StoreModProviderKind::SteamWorkshop
                                && AureliaUnavailable::is(&e)
                            {
                                this.catalog = CatalogLoad::AureliaUnavailable;
                            } else {
                                let auth_required = provider
                                    == StoreModProviderKind::SteamWorkshop
                                    && AureliaAuthRequired::of(&e).is_some();
                                if auth_required
                                    && let Some(store) = crate::steam_library::steam_store(cx)
                                {
                                    store.mark_aurelia_logged_out();
                                }
                                this.catalog = CatalogLoad::Failed {
                                    message: SharedString::from(format!("{e:#}")),
                                    auth_required,
                                };
                            }
                            this.rebuild_catalog_cache();
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn load_installed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.installed_gen = self.installed_gen.wrapping_add(1);
        let generation = self.installed_gen;
        let Some(id) = self.selected_game.clone() else {
            self.mods_view = None;
            self.sync_catalog_installed_state();
            self.sync_detail_installed_state();
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.mods(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.installed_gen != generation {
                    return;
                }
                match res {
                    Ok(view) => this.mods_view = Some(view),
                    Err(e) => {
                        tracing::warn!("loading installed mods: {e:#}");
                        this.mods_view = None;
                    }
                }
                this.sync_catalog_installed_state();
                this.sync_detail_installed_state();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn download_card(
        &mut self,
        card: ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        if self.is_selected_running(cx) || self.downloading_card_id.is_some() {
            return;
        }
        self.downloading_card_id = Some(card.id.clone());
        cx.notify();
        let b = backend(cx).clone();
        let progress = ModProgress::default();
        let card_clone = card.clone();
        let id_for_task = id.clone();
        let task = run(cx, async move {
            b.install_store_mod_card(&id_for_task, &card_clone, progress)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.downloading_card_id = None;
                match res {
                    Ok(StoreInstallOutcome::Installed { names }) => {
                        let summary = if names.len() <= 1 {
                            t_args(
                                "manage.mod_store.installed_one",
                                &[(
                                    "name",
                                    names.first().map(String::as_str).unwrap_or(&card.name),
                                )],
                            )
                        } else {
                            t_args(
                                "manage.mod_store.installed_many",
                                &[
                                    ("name", card.name.as_str()),
                                    ("count", &(names.len() - 1).to_string()),
                                ],
                            )
                        };
                        notify_success(summary, window, cx);
                        if matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. }) {
                            if let CatalogLoad::Ready(page) = &mut this.catalog {
                                if let Some(entry) = page.cards.iter_mut().find(|c| c.id == card.id)
                                {
                                    entry.installed_mod_id = Some(card.id.clone());
                                    entry.has_update = false;
                                }
                                this.rebuild_filtered_cards();
                            }
                            if let Some(detail) = &mut this.detail_page
                                && detail.card.id == card.id
                            {
                                detail.card.installed_mod_id = Some(card.id.clone());
                                detail.card.has_update = false;
                            }
                            cx.notify();
                        } else {
                            this.load_installed(window, cx);
                        }
                    }
                    Ok(StoreInstallOutcome::WaitingForNxm { url, mod_name }) => {
                        let opened_in_app =
                            if let ModStoreAction::NexusBrowser { domain, mod_id, .. } =
                                &card.action
                            {
                                let job = nexus_window::PendingNexusJob {
                                    game_id: id.clone(),
                                    domain: domain.clone(),
                                    mod_id: *mod_id,
                                    mod_name: card.name.clone(),
                                    version: card.version.clone(),
                                    author: (!card.author.is_empty()).then(|| card.author.clone()),
                                    summary: (!card.summary.is_empty())
                                        .then(|| card.summary.clone()),
                                };
                                nexus_window::open_nexus_mod_window(
                                    job,
                                    url.clone(),
                                    cx.entity().downgrade(),
                                    window,
                                    cx,
                                )
                            } else {
                                false
                            };
                        if !opened_in_app && let Some(valid) = irori_ui::web_url(&url) {
                            cx.open_url(&valid);
                        }
                        this.waiting_nxm = Some((mod_name, url));
                        cx.notify();
                    }
                    Ok(StoreInstallOutcome::NeedsFomod(prompt)) => {
                        fomod::open_fomod_dialog(prompt, cx.entity().downgrade(), window, cx);
                        cx.notify();
                    }
                    Err(e) => {
                        ui::push_error_toast(&e, window, cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn unsubscribe_workshop_card(
        &mut self,
        card: ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ModStoreAction::SteamWorkshopSubscribe {
            published_file_id, ..
        } = card.action
        else {
            return;
        };
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        if self.is_selected_running(cx) || self.downloading_card_id.is_some() {
            return;
        }
        self.downloading_card_id = Some(card.id.clone());
        cx.notify();
        let b = backend(cx).clone();
        let task = run(cx, async move {
            b.workshop_unsubscribe(&id, published_file_id).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.downloading_card_id = None;
                match res {
                    Ok(()) => {
                        if let CatalogLoad::Ready(page) = &mut this.catalog {
                            if this.provider == StoreModProviderKind::SteamWorkshop
                                && this.workshop_scope == WorkshopScope::Subscribed
                            {
                                page.cards.retain(|c| c.id != card.id);
                                page.total = page.cards.len();
                            } else if let Some(entry) =
                                page.cards.iter_mut().find(|c| c.id == card.id)
                            {
                                entry.installed_mod_id = None;
                                entry.has_update = false;
                            }
                            this.rebuild_catalog_cache();
                        }
                        if let Some(detail) = &mut this.detail_page
                            && detail.card.id == card.id
                        {
                            detail.card.installed_mod_id = None;
                            detail.card.has_update = false;
                        }
                        notify_success(
                            t_args(
                                "manage.mod_store.workshop.unsubscribed_notice",
                                &[("name", card.name.as_str())],
                            ),
                            window,
                            cx,
                        );
                    }
                    Err(e) => ui::push_error_toast(&e, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn selected_game_title(&self) -> Option<SharedString> {
        let id = self.selected_game.as_ref()?;
        self.games
            .iter()
            .find(|g| g.id() == *id)
            .map(|g| SharedString::from(g.title.clone()))
    }
}

impl Render for ModStoreSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        register_zone(ZoneSlot::Content, &self.focus_handle, window, cx);
        let running = self.is_selected_running(cx);
        let rem_px: f32 = window.rem_size().into();
        let vis_w_px: f32 = irori_ui::style::visible_size(window).width.into();
        let win_rem = vis_w_px / rem_px.max(1.0);
        let show_rail = !(self.detail_page.is_some() && win_rem < 68.0);
        let rail = show_rail.then(|| self.render_game_rail(window, cx));
        let mut right = v_flex().flex_1().min_w_0().h_full().min_h_0().gap_3();

        if running {
            right = right.child(ui::status_banner(
                "mod-store-running-lock",
                IconName::TriangleAlert,
                cx.theme().warning,
                t("manage.mod_store.running_lock"),
                None,
                cx,
            ));
        }

        if let Some(prog) = &self.nexus_download_progress {
            right = right.child(ui::nexus_download_banner(prog, cx));
        } else if let Some((mod_name, _)) = &self.waiting_nxm {
            let dismiss_tip = t("manage.mod_store.cancel");
            let dismiss_btn = Button::new("mod-store-dismiss-nxm")
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::X)
                .tooltip(dismiss_tip.clone())
                .accessibility_label(dismiss_tip)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.waiting_nxm = None;
                    cx.notify();
                }))
                .into_any_element();
            right = right.child(ui::status_banner(
                "mod-store-waiting-nxm",
                IconName::Loader,
                cx.theme().primary,
                t_args(
                    "manage.mod_store.waiting_nxm",
                    &[("name", mod_name.as_str())],
                ),
                Some(dismiss_btn),
                cx,
            ));
        }

        let body: AnyElement = if self.selected_game.is_none() {
            let empty_msg = match &self.scope {
                GameScope::Collection(_) => t("manage.mod_store.no_games_in_collection"),
                _ => t("manage.mod_store.no_games"),
            };
            div()
                .p_6()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(empty_msg)
                .into_any_element()
        } else if self.detail_page.is_some() {
            self.render_detail_page(window, cx)
        } else {
            match self.sub_view {
                ModStoreSubView::Catalog => self.render_catalog(window, cx),
                ModStoreSubView::Installed => self.render_installed(window, cx),
                ModStoreSubView::Config => v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_3()
                    .children(self.render_game_hero(window, cx))
                    .child(
                        div()
                            .id("mod-store-config-scroll")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(self.render_config_editor(window, cx)),
                    )
                    .into_any_element(),
            }
        };

        h_flex()
            .image_cache(self.images.clone())
            .id("mod-store-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .min_h_0()
            .items_stretch()
            .gap_3p5()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape"
                    && this.detail_page.is_some()
                    && !gpui_kit::component::WindowExt::has_active_dialog(window, cx)
                {
                    this.close_detail_page(cx);
                }
            }))
            .on_drop(cx.listener(Self::on_paths_dropped))
            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                style
                    .bg(cx.theme().drop_target)
                    .rounded(cx.theme().radius_lg)
            })
            .children(rail)
            .child(right.child(body))
            .into_any_element()
    }
}
