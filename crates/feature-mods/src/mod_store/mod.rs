//! Unified PC Mod Store (`Stores > Mods`): browse and 1-click download mods
//! from Thunderstore, GameBanana, and Nexus Mods, manage profiles & load order,
//! resolve per-file conflicts, and visually edit mod config files.

use irori_services_mods::ModsServiceExt as _;
mod actions;
mod bulk;
mod catalog;
pub(crate) mod collections;
mod config;
mod detail_page;
mod fomod;
mod game_rail;
mod hero;
#[cfg(test)]
pub(crate) use hero::{HERO_LEFT_SCRIM_STOP, HERO_RIGHT_SCRIM_STOP};
mod installed;
pub(crate) mod nexus_connect;
mod nexus_window;
pub use nexus_window::open_nexus_companion;
mod render;
mod scope;
mod selection;
mod ui;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, SharedString, Subscription, Task,
    UniformListScrollHandle, Window,
};
use irori_core::{AureliaAuthRequired, AureliaUnavailable, Event, GameId, GameInfo, Runner};
use irori_services::Backend;
use irori_services_mods::{
    ModConfigDocument, ModConfigFileSummary, ModStoreCard, StoreModProviderKind, StoreModSort,
    StoreModUpdateInfo, StoreNexusUser,
};
use irori_services_mods::{ModStoreSearchPage, ModsView};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::i18n::t;
use irori_ui::{backend, models, run};
use scope::GameScope;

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
    collections: collections::CollectionsState,
    aurelia_enabled: bool,
    sort: StoreModSort,
    alphabetical: bool,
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
    sorting_loot: bool,
    show_deploy_options: bool,
    tool_output: Option<(String, usize)>,
    selection: selection::CardSelection,
    installed_selection: irori_services_mods::mod_batch::InstalledSelection,
    bulk: Option<bulk::BulkQueue>,
    bulk_folded: bool,
    bulk_retry: Option<(GameId, Vec<bulk::BulkItem>)>,
    bulk_failures: Option<bulk::BulkFailureReport>,
    removing_installed_bulk: bool,
    expanded_conflict_mod: Option<String>,
    expanded_mod_files: Vec<String>,
    visible_files: usize,
    compact_picker: bool,
    with_mods_only: bool,
    group_ui: installed::groups::GroupUi,
    group_input: Entity<InputState>,
    installed_search: Entity<InputState>,
    new_profile_input: Entity<InputState>,
    show_new_profile: bool,
    // Config editor state
    config_files: Vec<ModConfigFileSummary>,
    selected_config: Option<PathBuf>,
    config_doc: Option<ModConfigDocument>,
    editor: config::Session,
    config_raw_mode: bool,
    config_raw_dirty: bool,
    file_search: Entity<InputState>,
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
    initial_selection_done: bool,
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

struct StoreInputs {
    search: Entity<InputState>,
    game_filter: Entity<InputState>,
    installed_search: Entity<InputState>,
    new_profile: Entity<InputState>,
    file_search: Entity<InputState>,
    config_search: Entity<InputState>,
    config_raw: Entity<EditorState>,
}

fn create_store_inputs(window: &mut Window, cx: &mut Context<ModStoreSection>) -> StoreInputs {
    StoreInputs {
        search: new_input(t("manage.mod_store.search_placeholder"), window, cx),
        game_filter: new_input(t("manage.mod_store.filter_games"), window, cx),
        installed_search: new_input(t("manage.mod_store.search_placeholder"), window, cx),
        new_profile: new_input(t("manage.mod_store.profile_name_placeholder"), window, cx),
        file_search: new_input(t("manage.mod_store.picker.files"), window, cx),
        config_search: new_input(t("manage.mod_store.config.search_placeholder"), window, cx),
        config_raw: cx.new(|cx| EditorState::new(window, cx).soft_wrap(true)),
    }
}

fn build_store_subs(
    inputs: &StoreInputs,
    window: &mut Window,
    cx: &mut Context<ModStoreSection>,
) -> Vec<Subscription> {
    let m = models(cx).clone();
    let art = art_store(cx);
    vec![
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
        cx.subscribe(&inputs.game_filter, |this, state, e: &InputEvent, cx| {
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
            &inputs.search,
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
                    if collections::is_collections_view(this) {
                        this.load_collections(0, false, w, cx);
                    } else {
                        this.load_catalog(1, false, w, cx);
                    }
                }
                _ => {}
            },
        ),
        cx.subscribe_in(
            &inputs.new_profile,
            window,
            |this, _, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.create_profile_from_input(w, cx);
                }
            },
        ),
        cx.subscribe(&inputs.installed_search, |_, _, _: &InputEvent, cx| {
            cx.notify()
        }),
        cx.subscribe(&inputs.file_search, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&inputs.config_search, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        }),
        cx.subscribe(&inputs.config_raw, |this, state, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                this.editor.revision = this.editor.revision.wrapping_add(1);
                let dirty = this
                    .config_doc
                    .as_ref()
                    .is_some_and(|doc| state.read(cx).value().as_ref() != doc.raw_text.as_str());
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
    ]
}

impl ModStoreSection {
    pub(crate) fn new(
        initial_game: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let inputs = create_store_inputs(window, cx);
        let mut subs = build_store_subs(&inputs, window, cx);
        subs.push(
            cx.observe_global_in::<nexus_connect::NexusConnected>(window, |this, w, cx| {
                let user = cx.global::<nexus_connect::NexusConnected>().0.clone();
                if collections::is_collections_view(this) {
                    this.nexus_user = Some(user);
                    cx.notify();
                } else {
                    this.set_nexus_user_and_reload(Some(user), w, cx);
                }
            }),
        );
        let StoreInputs {
            search: search_input,
            game_filter: game_filter_input,
            installed_search,
            new_profile: new_profile_input,
            file_search,
            config_search,
            config_raw: config_raw_input,
        } = inputs;

        let installed = backend(cx).moddable_games(true);
        let (initial_scope, games) = match &initial_game {
            Some(id) if !installed.iter().any(|g| g.id() == *id) => {
                (GameScope::AllGames, backend(cx).moddable_games(false))
            }
            _ => (GameScope::InstalledOnly, installed),
        };
        let initial_selection_done = initial_game.is_some();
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

        let aurelia_enabled = models(cx).settings.read(cx).app.steam_use_aurelia;
        let events = Self::spawn_mod_events(window, cx);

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
            collections: collections::CollectionsState::default(),
            aurelia_enabled,
            sort: StoreModSort::Popular,
            alphabetical: false,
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
            sorting_loot: false,
            show_deploy_options: false,
            tool_output: None,
            selection: selection::CardSelection::default(),
            installed_selection: irori_services_mods::mod_batch::InstalledSelection::default(),
            bulk: None,
            bulk_folded: false,
            bulk_retry: None,
            bulk_failures: None,
            removing_installed_bulk: false,
            expanded_conflict_mod: None,
            expanded_mod_files: Vec::new(),
            visible_files: 40,
            compact_picker: false,
            with_mods_only: false,
            group_ui: Default::default(),
            group_input: new_input(t("manage.mod_store.groups.name"), window, cx),
            installed_search,
            new_profile_input,
            show_new_profile: false,
            config_files: Vec::new(),
            selected_config: None,
            config_doc: None,
            editor: Default::default(),
            config_raw_mode: false,
            config_raw_dirty: false,
            file_search,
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
            initial_selection_done,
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
        if self.config_raw_dirty && self.selected_game.as_ref() != Some(&id) {
            self.guard_editor(
                move |s, w, c| s.select_game_internal(id, explicit, w, c),
                cx,
            );
            return;
        }
        if explicit {
            self.compact_picker = false;
            cx.notify();
            self.initial_selection_done = true;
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
        self.group_ui = Default::default();
        self.installed_search
            .update(cx, |input, cx| input.set_value("", window, cx));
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
        self.selection.end();
        self.installed_selection.end();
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
            if collections::is_collections_view(self) {
                self.load_collections(0, false, window, cx);
            } else {
                self.load_catalog(1, false, window, cx);
            }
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
                if collections::is_collections_view(this) {
                    this.load_collections(0, false, w, cx);
                } else {
                    this.load_catalog(1, false, w, cx);
                }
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
                    Ok(view) => {
                        let valid: std::collections::HashSet<&str> =
                            view.list.mods.iter().map(|m| m.id.as_str()).collect();
                        this.installed_selection.prune(&valid);
                        if view.list.mods.is_empty() {
                            this.installed_selection.end();
                        }
                        this.mods_view = Some(view);
                    }
                    Err(e) => {
                        tracing::warn!("loading installed mods: {e:#}");
                        this.mods_view = None;
                        this.installed_selection.end();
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

    fn spawn_mod_events(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let mut rx = backend(cx).subscribe();
        cx.spawn_in(window, async move |this, cx| {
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
                    Ok(Event::ModToolFinished {
                        id,
                        tool_name,
                        written_delta,
                    }) => {
                        if let Err(e) = this.update_in(cx, |this, w, cx| {
                            if this.selected_game.as_ref() == Some(&id) {
                                if written_delta > 0 {
                                    this.tool_output = Some((tool_name, written_delta));
                                }
                                this.load_installed(w, cx);
                                cx.notify();
                            }
                        }) {
                            tracing::debug!("mod store closed during tool finish: {e:#}");
                        }
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
            }
        })
    }

    pub(super) fn selected_game_title(&self) -> Option<SharedString> {
        self.selected_game_info().map(|g| g.title.clone().into())
    }
}
