//! Unified PC Mod Store (`Stores > Mods`): browse and 1-click download mods
//! from Thunderstore, GameBanana, and Nexus Mods, manage profiles & load order,
//! resolve per-file conflicts, and visually edit mod config files.

use irori_services_mods::ModsServiceExt as _;
mod actions;
mod catalog;
mod config;
mod detail_page;
mod fomod;
mod game_rail;
mod hero;
#[cfg(test)]
pub(crate) use hero::{HERO_LEFT_SCRIM_STOP, HERO_RIGHT_SCRIM_STOP};
mod installed;
mod nexus_connect;
mod nexus_window;
pub use nexus_window::open_nexus_companion;
mod scope;
mod ui;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Size, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Task, UniformListScrollHandle, Window, div,
};
use irori_core::{AureliaAuthRequired, AureliaUnavailable, Event, GameId, GameInfo, Runner};
use irori_services::Backend;
use irori_services_mods::{
    ModConfigDocument, ModConfigFileSummary, ModStoreCard, StoreModProviderKind, StoreModSort,
    StoreModUpdateInfo, StoreNexusUser,
};
use irori_services_mods::{ModStoreSearchPage, ModsView};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::focus_zones::{ZoneSlot, register_zone};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models, run};
use scope::GameScope;

use crate::common::{cap_icon_btn, muted_sm};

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
pub(crate) enum CatalogViewMode {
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

fn new_input(
    placeholder: SharedString,
    window: &mut Window,
    cx: &mut Context<ModStoreSection>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
}

impl ModStoreSection {
    pub(crate) fn new(
        initial_game: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let search_input = new_input(t("manage.mod_store.search_placeholder"), window, cx);
        let game_filter_input = new_input(t("manage.mod_store.filter_games"), window, cx);
        let new_profile_input =
            new_input(t("manage.mod_store.profile_name_placeholder"), window, cx);
        let config_search = new_input(t("manage.mod_store.config.search_placeholder"), window, cx);
        let config_raw_input = cx.new(|cx| EditorState::new(window, cx).soft_wrap(true));

        let installed = backend(cx).moddable_games(true);
        let (initial_scope, games) = match &initial_game {
            Some(id) if !installed.iter().any(|g| g.id() == *id) => {
                (GameScope::AllGames, backend(cx).moddable_games(false))
            }
            _ => (GameScope::InstalledOnly, installed),
        };
        let user_picked_game = initial_game.is_some();
        let selected_game = initial_game.or_else(|| {
            games
                .iter()
                .min_by(|a, b| {
                    b.is_installed
                        .cmp(&a.is_installed)
                        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                })
                .map(|g| g.id())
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
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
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

    pub(super) fn clear_catalog_images(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
    }

    pub(crate) fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_catalog_images(window, cx);
        self.rail_images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.clear_config_state();
    }

    pub(super) fn set_nexus_user_and_reload(
        &mut self,
        user: Option<StoreNexusUser>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nexus_user = user;
        self.load_catalog(1, false, window, cx);
        self.reload_detail_page(window, cx);
        cx.notify();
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
        self.clear_catalog_images(window, cx);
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

    pub(super) fn spawn_game_op<T, F, Fut>(
        &self,
        make_fut: F,
        on_done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        F: FnOnce(Backend, GameId) -> Fut,
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
    {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        let task = run(cx, make_fut(backend(cx), id));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| on_done(this, res, w, cx));
        })
        .detach();
    }

    pub(super) fn spawn_game_ok<T, F, Fut>(
        &self,
        make_fut: F,
        on_ok: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        F: FnOnce(Backend, GameId) -> Fut,
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
    {
        self.spawn_game_op(
            make_fut,
            move |this, res, w, cx| match res {
                Ok(val) => on_ok(this, val, w, cx),
                Err(e) => ui::push_error_toast(&e, w, cx),
            },
            window,
            cx,
        );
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
        let Some(id) = self.selected_game.as_ref() else {
            self.catalog = CatalogLoad::Idle;
            cx.notify();
            return;
        };
        let (provider, workshop_scope) = (self.provider, self.workshop_scope);
        if provider == StoreModProviderKind::SteamWorkshop
            && !backend(cx).supports_steam_workshop(id, false)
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
        let (query, sort) = (self.query.clone(), self.sort);
        self.spawn_game_op(
            move |b, id| async move {
                if provider == StoreModProviderKind::SteamWorkshop
                    && workshop_scope == WorkshopScope::Subscribed
                {
                    return actions::fetch_workshop_subscribed_page(&b, &id, &query, sort).await;
                }
                b.mod_store_search(
                    &id,
                    &query,
                    provider,
                    sort,
                    page,
                    workshop_cursor.as_deref(),
                )
                .await
            },
            move |this, res, _, cx| {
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
                    Err(e) if !append => {
                        if provider == StoreModProviderKind::SteamWorkshop
                            && AureliaUnavailable::is(&e)
                        {
                            this.catalog = CatalogLoad::AureliaUnavailable;
                        } else {
                            let auth_required = provider == StoreModProviderKind::SteamWorkshop
                                && AureliaAuthRequired::of(&e).is_some();
                            if auth_required
                                && let Some(store) = irori_ui::store_ports::steam_port(cx)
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
                    Err(_) => {}
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    pub(super) fn load_installed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.installed_gen = self.installed_gen.wrapping_add(1);
        let generation = self.installed_gen;
        if self.selected_game.is_none() {
            self.mods_view = None;
            self.sync_catalog_installed_state();
            self.sync_detail_installed_state();
            return;
        }
        self.spawn_game_op(
            |b, id| async move { b.mods(&id).await },
            move |this, res, _, cx| {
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
            },
            window,
            cx,
        );
    }

    pub(super) fn selected_game_title(&self) -> Option<SharedString> {
        self.selected_game_info().map(|g| g.title.clone().into())
    }
}

impl Render for ModStoreSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        register_zone(ZoneSlot::Content, &self.focus_handle, window, cx);
        let running = self.is_selected_running(cx);
        let show_rail = !(self.detail_page.is_some() && ui::window_rem_width(window) < 68.0);
        let rail = show_rail.then(|| self.render_game_rail(window, cx));
        let mut right = v_flex().flex_1().min_w_0().h_full().min_h_0().gap_3();

        let c = UiColors::of(cx);
        if running {
            right = right.child(ui::status_banner(
                "mod-store-running-lock",
                IconName::TriangleAlert,
                c.warning,
                t("manage.mod_store.running_lock"),
                None,
                cx,
            ));
        }

        if let Some(prog) = &self.nexus_download_progress {
            right = right.child(ui::nexus_download_banner(prog, cx));
        } else if let Some((mod_name, _)) = &self.waiting_nxm {
            let dismiss_btn = cap_icon_btn(
                "mod-store-dismiss-nxm",
                Size::XSmall,
                IconName::X,
                t("manage.mod_store.cancel"),
                cx.listener(|this, _, _, cx| {
                    this.waiting_nxm = None;
                    cx.notify();
                }),
            )
            .into_any_element();
            right = right.child(ui::status_banner(
                "mod-store-waiting-nxm",
                IconName::Loader,
                c.primary,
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
            muted_sm(empty_msg, cx).p_6().into_any_element()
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
