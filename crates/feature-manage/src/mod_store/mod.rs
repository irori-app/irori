//! Unified PC Mod Store (`Stores > Mods`): browse and 1-click download mods
//! from Thunderstore, GameBanana, and Nexus Mods, manage profiles & load order,
//! resolve per-file conflicts, and visually edit mod config files.

mod catalog;
mod config;
mod fomod;
mod installed;
mod nexus_window;
mod scope;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, SharedString, Styled as _,
    StyledImage as _, Subscription, Task, UniformListScrollHandle, Window, div, linear_color_stop,
    linear_gradient, rems,
};
use irori_core::{Event, GameId, GameInfo};
use irori_services::{
    ModConfigDocument, ModConfigFileSummary, ModProgress, ModStoreAction, ModStoreCard,
    ModStoreSearchPage, ModsView, RemovedModUndo, StoreInstallOutcome, StoreModProviderKind,
    StoreModSort, StoreModSource, StoreModUpdateInfo, StoreNexusUser,
};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::components::{CapsuleTab, CapsuleTabs, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models, run};
use scope::GameScope;

const NEXUS_KEY_PAGE: &str = "https://www.nexusmods.com/settings/api-keys";
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ModStoreSubView {
    #[default]
    Catalog,
    Installed,
    Config,
}

pub(super) enum CatalogLoad {
    Idle,
    Loading,
    Ready(ModStoreSearchPage),
    Failed(SharedString),
}

#[derive(Debug, Clone)]
struct GameChoice {
    id: GameId,
    title: SharedString,
}

impl SelectItem for GameChoice {
    type Value = GameId;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

pub(crate) struct ModStoreSection {
    scope: GameScope,
    games: Vec<Arc<GameInfo>>,
    game_select: Entity<SelectState<SearchableVec<GameChoice>>>,
    selected_game: Option<GameId>,
    sub_view: ModStoreSubView,
    provider: StoreModProviderKind,
    sort: StoreModSort,
    page: u32,
    query: String,
    search_input: Entity<InputState>,
    catalog: CatalogLoad,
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
    images: Entity<LruImageCache>,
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
        let mod_counts = backend(cx).installed_mod_counts(&games);
        let choices = Self::build_game_choices(&games, &mod_counts);
        let selected_game = initial_game.or_else(|| choices.first().map(|c| c.id.clone()));
        let initial_ix = selected_game
            .as_ref()
            .and_then(|id| choices.iter().position(|c| &c.id == id))
            .map(|r| IndexPath::default().row(r));
        let game_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(choices), initial_ix, window, cx).searchable(true)
        });

        let m = models(cx).clone();
        let art = art_store(cx);
        let subs = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &game_select,
                window,
                |this, _, e: &SelectEvent<SearchableVec<GameChoice>>, w, cx| {
                    if let SelectEvent::Confirm(Some(gid)) = e {
                        this.select_game(gid.clone(), w, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &search_input,
                window,
                |this, state, e: &InputEvent, w, cx| match e {
                    InputEvent::Change => {
                        let q = state.read(cx).value().to_string();
                        if q != this.query {
                            this.query = q;
                            this.schedule_search(w, cx);
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        this.query = state.read(cx).value().to_string();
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
                            this.sync_game_select(w, cx);
                            if this.selected_game.as_ref() == Some(&changed) {
                                this.waiting_nxm = None;
                                this.nexus_download_progress = None;
                                this.load_installed(w, cx);
                                this.load_configs(w, cx);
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
            game_select,
            selected_game,
            sub_view: ModStoreSubView::Catalog,
            provider: StoreModProviderKind::All,
            sort: StoreModSort::Popular,
            page: 1,
            query: String::new(),
            search_input,
            catalog: CatalogLoad::Idle,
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
            images: LruImageCache::new(48, cx),
            _search_debounce: None,
            _events: events,
            _subs: subs,
        };
        this.load_nexus_user(window, cx);
        if this.selected_game.is_some() {
            this.load_installed(window, cx);
            this.load_configs(window, cx);
            this.load_catalog(1, false, window, cx);
        }
        this
    }

    fn build_game_choices(
        games: &[Arc<GameInfo>],
        mod_counts: &HashMap<GameId, usize>,
    ) -> Vec<GameChoice> {
        let mut sorted: Vec<&Arc<GameInfo>> = games.iter().collect();
        sorted.sort_by(|a, b| {
            let ca = mod_counts.get(&a.id()).copied().unwrap_or(0);
            let cb = mod_counts.get(&b.id()).copied().unwrap_or(0);
            cb.cmp(&ca)
                .then_with(|| b.is_installed.cmp(&a.is_installed))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        sorted
            .into_iter()
            .map(|g| {
                let id = g.id();
                let title = match mod_counts.get(&id).copied().unwrap_or(0) {
                    0 => SharedString::from(g.title.clone()),
                    1 => SharedString::from(format!("{} (1 mod)", g.title)),
                    n => SharedString::from(format!("{} ({n} mods)", g.title)),
                };
                GameChoice { id, title }
            })
            .collect()
    }

    fn sync_game_select(&self, window: &mut Window, cx: &mut Context<Self>) {
        let mod_counts = backend(cx).installed_mod_counts(&self.games);
        let choices = Self::build_game_choices(&self.games, &mod_counts);
        let selected_ix = self
            .selected_game
            .as_ref()
            .and_then(|id| choices.iter().position(|c| &c.id == id))
            .map(|r| IndexPath::default().row(r));
        self.game_select.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(choices), window, cx);
            s.set_selected_index(selected_ix, window, cx);
        });
    }

    pub(crate) fn select_game(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.games.iter().any(|g| g.id() == id) {
            self.scope = GameScope::AllGames;
            self.games = backend(cx).moddable_games(false);
        }
        if self.selected_game.as_ref() == Some(&id) && !matches!(self.catalog, CatalogLoad::Idle) {
            return;
        }
        self.selected_game = Some(id);
        self.sync_game_select(window, cx);
        self.updates.clear();
        self.expanded_conflict_mod = None;
        self.expanded_mod_files.clear();
        self.selected_config = None;
        self.config_doc = None;
        self.load_installed(window, cx);
        self.load_configs(window, cx);
        self.load_catalog(1, false, window, cx);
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
        if append {
            self.loading_more = true;
        } else {
            self.catalog = CatalogLoad::Loading;
            self.page = 1;
        }
        cx.notify();
        let b = backend(cx).clone();
        let query = self.query.clone();
        let provider = self.provider;
        let sort = self.sort;
        let task = run(cx, async move {
            b.mod_store_search(&id, &query, provider, sort, page).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.loading_more = false;
                match res {
                    Ok(mut next) => {
                        this.page = page;
                        if append
                            && let CatalogLoad::Ready(mut existing) =
                                std::mem::replace(&mut this.catalog, CatalogLoad::Idle)
                        {
                            existing.cards.append(&mut next.cards);
                            existing.has_more = next.has_more;
                            existing.total = next.total.max(existing.total);
                            this.catalog = CatalogLoad::Ready(existing);
                        } else {
                            this.catalog = CatalogLoad::Ready(next);
                        }
                    }
                    Err(e) => {
                        if !append {
                            this.catalog =
                                CatalogLoad::Failed(SharedString::from(format!("{e:#}")));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_catalog_installed_state(&mut self) {
        let Some(view) = &self.mods_view else {
            return;
        };
        let CatalogLoad::Ready(page) = &mut self.catalog else {
            return;
        };
        for card in &mut page.cards {
            let src = match &card.action {
                ModStoreAction::DirectThunderstore {
                    community,
                    namespace,
                    name,
                    ..
                } => StoreModSource::Thunderstore {
                    community: community.clone(),
                    namespace: namespace.clone(),
                    name: name.clone(),
                },
                ModStoreAction::DirectGameBanana {
                    game_id, mod_id, ..
                } => StoreModSource::GameBanana {
                    game_id: *game_id,
                    mod_id: *mod_id,
                    file_id: 0,
                },
                ModStoreAction::DirectNexus { domain, mod_id, .. }
                | ModStoreAction::NexusBrowser { domain, mod_id, .. } => StoreModSource::Nexus {
                    domain: domain.clone(),
                    mod_id: *mod_id,
                    file_id: 0,
                },
            };
            let found = view.list.find_source(&src);
            card.installed_mod_id = found.map(|m| m.id.clone());
            card.installed_version = found.and_then(|m| m.version.clone());
            if found.is_none() {
                card.has_update = false;
            }
        }
    }

    pub(super) fn load_installed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_game.clone() else {
            self.mods_view = None;
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.mods(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(view) = task.await {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.mods_view = Some(view);
                    this.sync_catalog_installed_state();
                    cx.notify();
                });
            }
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
                        window.push_notification(Notification::success(summary), cx);
                        this.load_installed(window, cx);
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
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn push_undo_remove_toast(undo: RemovedModUndo, window: &mut Window, cx: &mut App) {
        let name = undo.entry.name.clone();
        let b = backend(cx).clone();
        let undo_for_click = undo.clone();
        let note = Notification::info(t_args(
            "manage.mod_store.removed_notice",
            &[("name", name.as_str())],
        ))
        .action(move |_, _, _| {
            let b = b.clone();
            let u = undo_for_click.clone();
            Button::new("mod-undo-remove")
                .primary()
                .xsmall()
                .label(t("manage.mod_store.undo"))
                .on_click(move |_, window, cx| {
                    let b = b.clone();
                    let u = u.clone();
                    let task = run(cx, async move { b.undo_remove_mod(u).await });
                    window
                        .spawn(cx, async move |cx| {
                            let res = task.await;
                            let _ = cx.update(|w, cx| match res {
                                Ok(()) => {
                                    w.push_notification(
                                        Notification::success(t("manage.mod_store.restored")),
                                        cx,
                                    );
                                }
                                Err(e) => {
                                    w.push_notification(Notification::error(format!("{e:#}")), cx);
                                }
                            });
                        })
                        .detach();
                })
        });
        window.push_notification(note, cx);
    }

    pub(super) fn open_nexus_connect_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.mod_store.nexus.key_placeholder"))
                .masked(true)
        });
        let section = cx.entity().downgrade();
        let current_user = self.nexus_user.clone();
        let width = window.rem_size() * 32.;
        window.open_dialog(cx, move |dialog, _, cx| {
            let theme = cx.theme();
            let input_for_save = key_input.clone();
            let sec_for_keys = section.clone();
            let sec_for_save = section.clone();
            let sec_for_disc = section.clone();

            if let Some(u) = current_user.clone() {
                let tier = if u.is_premium { "Premium" } else { "Free" };
                let account_note = if u.is_premium {
                    t("manage.mod_store.nexus.premium_account_note")
                } else {
                    t("manage.mod_store.nexus.free_account_note")
                };
                return dialog
                    .title(t("manage.mod_store.nexus.account_title"))
                    .w(width)
                    .child(
                        v_flex()
                            .w_full()
                            .gap_4()
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_2()
                                    .p_4()
                                    .rounded(theme.radius_lg)
                                    .bg(theme.secondary)
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                Icon::new(IconName::Check)
                                                    .small()
                                                    .text_color(theme.success),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(theme.foreground)
                                                    .child(u.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(theme.background.opacity(0.6))
                                                    .border_1()
                                                    .border_color(theme.border)
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(tier),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(account_note),
                                    ),
                            )
                            .child(
                                DialogFooter::new()
                                    .child(
                                        Button::new("mod-store-nexus-switch")
                                            .outline()
                                            .rounded(gpui_kit::px(999.0))
                                            .label(t("manage.mod_store.nexus.switch_account"))
                                            .on_click(move |_, window, cx| {
                                                if !nexus_window::open_nexus_key_capture(
                                                    NEXUS_KEY_PAGE.to_string(),
                                                    sec_for_keys.clone(),
                                                    window,
                                                    cx,
                                                ) && let Some(u) = irori_ui::web_url(NEXUS_KEY_PAGE)
                                                {
                                                    cx.open_url(&u);
                                                }
                                            }),
                                    )
                                    .child(
                                        Button::new("mod-store-nexus-disconnect")
                                            .danger()
                                            .outline()
                                            .rounded(gpui_kit::px(999.0))
                                            .label(t("manage.mod_store.nexus.disconnect"))
                                            .on_click(move |_, window, cx| {
                                                let b = backend(cx).clone();
                                                let sec = sec_for_disc.clone();
                                                let task =
                                                    run(
                                                        cx,
                                                        async move { b.forget_nexus_key().await },
                                                    );
                                                window
                                                    .spawn(cx, async move |cx| {
                                                        let _ = task.await;
                                                        let _ = cx.update(|w, cx| {
                                                            w.close_dialog(cx);
                                                            let _ = sec.update(cx, |s, cx| {
                                                                s.nexus_user = None;
                                                                s.load_catalog(1, false, w, cx);
                                                            });
                                                        });
                                                    })
                                                    .detach();
                                            }),
                                    )
                                    .child(
                                        Button::new("mod-store-nexus-done")
                                            .primary()
                                            .rounded(gpui_kit::px(999.0))
                                            .label(t("manage.mod_store.nexus.done"))
                                            .on_click(|_, window, cx| window.close_dialog(cx)),
                                    ),
                            )
                            .into_any_element(),
                    );
            }

            dialog
                .title(t("manage.mod_store.nexus.dialog_title"))
                .w(width)
                .child(
                    v_flex()
                        .w_full()
                        .gap_4()
                        .child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .p_4()
                                .rounded(theme.radius_lg)
                                .bg(theme.secondary)
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    Button::new("mod-store-nexus-auto-connect")
                                        .primary()
                                        .w_full()
                                        .rounded(gpui_kit::px(999.0))
                                        .icon(IconName::Link)
                                        .label(t("manage.mod_store.nexus.auto_connect"))
                                        .on_click(move |_, window, cx| {
                                            if !nexus_window::open_nexus_key_capture(
                                                NEXUS_KEY_PAGE.to_string(),
                                                sec_for_keys.clone(),
                                                window,
                                                cx,
                                            ) && let Some(u) = irori_ui::web_url(NEXUS_KEY_PAGE)
                                            {
                                                cx.open_url(&u);
                                            }
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(t("manage.mod_store.nexus.auto_connect_hint")),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(t("manage.mod_store.nexus.manual_divider")),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .child(div().flex_1().child(Input::new(&key_input).small()))
                                        .child(
                                            Button::new("mod-store-nexus-save")
                                                .outline()
                                                .small()
                                                .rounded(gpui_kit::px(999.0))
                                                .label(t("manage.mod_store.nexus.connect"))
                                                .on_click(move |_, window, cx| {
                                                    let key = input_for_save
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .to_string();
                                                    if key.is_empty() {
                                                        return;
                                                    }
                                                    let b = backend(cx).clone();
                                                    let sec = sec_for_save.clone();
                                                    let task = run(cx, async move {
                                                        let user = b.set_nexus_key(key).await?;
                                                        let _ = b.handle_nxm_links().await;
                                                        Ok::<_, anyhow::Error>(user)
                                                    });
                                                    window
                                                        .spawn(cx, async move |cx| {
                                                            let res = task.await;
                                                            let _ = cx.update(|w, cx| match res {
                                                                Ok(user) => {
                                                                    w.close_dialog(cx);
                                                                    w.push_notification(
                                                                        Notification::success(
                                                                            t_args(
                                                                                "manage.mod_store.nexus.saved",
                                                                                &[(
                                                                                    "user",
                                                                                    user.name
                                                                                        .as_str(),
                                                                                )],
                                                                            ),
                                                                        ),
                                                                        cx,
                                                                    );
                                                                    let _ =
                                                                        sec.update(cx, |s, cx| {
                                                                            s.nexus_user =
                                                                                Some(user);
                                                                            s.load_catalog(
                                                                                1, false, w, cx,
                                                                            );
                                                                        });
                                                                }
                                                                Err(e) => {
                                                                    w.push_notification(
                                                                        Notification::error(
                                                                            format!("{e:#}"),
                                                                        ),
                                                                        cx,
                                                                    );
                                                                }
                                                            });
                                                        })
                                                        .detach();
                                                }),
                                        ),
                                ),
                        )
                        .into_any_element(),
                )
        });
    }

    fn render_top_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let selected_info = self
            .selected_game
            .as_ref()
            .and_then(|id| self.games.iter().find(|g| g.id() == *id))
            .cloned();
        let selected_cover = selected_info.as_ref().and_then(|g| {
            let url = g
                .art_cover
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| g.art_square.as_deref().filter(|s| !s.is_empty()))?;
            art_img(url, physical_width(rems(2.5), window), false, cx)
        });
        let selected_backdrop = selected_info
            .as_ref()
            .filter(|g| g.is_installed)
            .and_then(|g| {
                let url = g
                    .art_background
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .or_else(|| g.art_wide.as_deref().filter(|s| !s.is_empty()))
                    .or_else(|| g.art_cover.as_deref().filter(|s| !s.is_empty()))?;
                art_img(url, physical_width(rems(42.0), window).min(720), false, cx)
            });

        let installed_count = self.mods_view.as_ref().map_or(0, |v| v.list.mods.len());
        let nexus_btn_label = match &self.nexus_user {
            Some(u) => t_args("manage.mod_store.nexus.badge", &[("user", u.name.as_str())]),
            None => t("manage.mod_store.nexus.connect_short"),
        };
        let has_backdrop = selected_backdrop.is_some();

        let selected_tab_ix = match self.sub_view {
            ModStoreSubView::Catalog => 0,
            ModStoreSubView::Installed => 1,
            ModStoreSubView::Config => 2,
        };
        let sub_tabs = CapsuleTabs::new("mod-store-sub-tabs")
            .selected_index(selected_tab_ix)
            .when(has_backdrop, CapsuleTabs::translucent)
            .children([
                CapsuleTab::new(t("manage.mod_store.tab.catalog")).icon(IconName::Store),
                CapsuleTab::new(t_args(
                    "manage.mod_store.tab.installed",
                    &[("count", &installed_count.to_string())],
                ))
                .icon(IconName::Layers),
                CapsuleTab::new(t("manage.mod_store.tab.config")).icon(IconName::SlidersHorizontal),
            ])
            .on_click(cx.listener(|this, ix: &usize, w, cx| {
                match *ix {
                    0 => {
                        this.sub_view = ModStoreSubView::Catalog;
                    }
                    1 => {
                        this.sub_view = ModStoreSubView::Installed;
                        this.load_installed(w, cx);
                    }
                    2 => {
                        this.sub_view = ModStoreSubView::Config;
                        this.load_configs(w, cx);
                    }
                    _ => {}
                }
                cx.notify();
            }));

        let scope_toggle = self.render_scope_toggle(has_backdrop, cx);

        let theme = cx.theme();
        let scrim = theme.secondary;
        div()
            .relative()
            .w_full()
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .when_some(selected_backdrop, |banner, bg_img| {
                banner
                    .child(
                        div().absolute().inset_0().child(
                            bg_img
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .opacity(0.42),
                        ),
                    )
                    .child(div().absolute().inset_0().bg(linear_gradient(
                        90.,
                        linear_color_stop(scrim.opacity(0.82), 0.0),
                        linear_color_stop(scrim.opacity(0.45), 0.5),
                    )))
                    .child(div().absolute().inset_0().bg(linear_gradient(
                        270.,
                        linear_color_stop(scrim.opacity(0.80), 0.0),
                        linear_color_stop(scrim.opacity(0.0), 0.45),
                    )))
            })
            .child(
                h_flex()
                    .relative()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3p5()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w(rems(2.3))
                                    .h(rems(3.0))
                                    .flex_shrink_0()
                                    .rounded(theme.radius)
                                    .overflow_hidden()
                                    .bg(theme.muted)
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(match selected_cover {
                                        Some(img) => img
                                            .size_full()
                                            .object_fit(ObjectFit::Cover)
                                            .into_any_element(),
                                        None => div()
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(theme.muted_foreground)
                                            .child(Icon::new(IconName::Gamepad2).small())
                                            .into_any_element(),
                                    }),
                            )
                            .when(!self.games.is_empty(), |row| {
                                row.child(
                                    div().w(rems(22.0)).child(
                                        Select::new(&self.game_select).small().placeholder(t(
                                            "manage.mod_store.select_game_placeholder",
                                        )),
                                    ),
                                )
                            })
                            .child(scope_toggle),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2p5()
                            .child(sub_tabs)
                            .child(
                                Button::new("mod-store-connect-nexus")
                                    .small()
                                    .outline()
                                    .rounded(gpui_kit::px(999.0))
                                    .icon(if self.nexus_user.is_some() {
                                        IconName::Check
                                    } else {
                                        IconName::Link
                                    })
                                    .label(nexus_btn_label)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.open_nexus_connect_dialog(w, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ModStoreSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.is_selected_running(cx);
        let mut root = v_flex()
            .image_cache(self.images.clone())
            .id("mod-store-root")
            .size_full()
            .min_h_0()
            .gap_3()
            .on_drop(cx.listener(Self::on_paths_dropped))
            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                style
                    .bg(cx.theme().drop_target)
                    .rounded(cx.theme().radius_lg)
            })
            .child(self.render_top_bar(window, cx));

        if running {
            root = root.child(Alert::warning(
                "mod-store-running-lock",
                t("manage.mod_store.running_lock"),
            ));
        }

        if let Some(prog) = &self.nexus_download_progress {
            let pct = prog.percent.min(100);
            let mb = |b: u64| format!("{:.1} MB", b as f64 / (1024.0 * 1024.0));
            let detail = if prog.total > 0 {
                format!("{pct}% · {} / {}", mb(prog.received), mb(prog.total))
            } else if prog.received > 0 {
                mb(prog.received)
            } else {
                format!("{pct}%")
            };
            let fill = (pct.max(4) as f32) / 100.0;
            root = root.child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .px_3p5()
                    .py_2p5()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary)
                    .border_1()
                    .border_color(cx.theme().primary.opacity(0.45))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .child(Icon::new(IconName::Download).xsmall())
                                    .child(div().truncate().child(t_args(
                                        "manage.mod_store.nexus.downloading_in_app",
                                        &[("name", prog.name.as_str())],
                                    ))),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_color(cx.theme().muted_foreground)
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(rems(0.3))
                            .rounded_full()
                            .bg(cx.theme().muted)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui_kit::relative(fill))
                                    .bg(cx.theme().primary),
                            ),
                    ),
            );
        } else if let Some((mod_name, _)) = &self.waiting_nxm {
            root = root.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().primary.opacity(0.12))
                    .border_1()
                    .border_color(cx.theme().primary.opacity(0.4))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(Icon::new(IconName::Loader).xsmall())
                            .child(t_args(
                                "manage.mod_store.waiting_nxm",
                                &[("name", mod_name.as_str())],
                            )),
                    )
                    .child(
                        Button::new("mod-store-dismiss-nxm")
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.waiting_nxm = None;
                                cx.notify();
                            })),
                    ),
            );
        }

        if self.selected_game.is_none() {
            let empty_msg = match &self.scope {
                GameScope::Collection(_) => t("manage.mod_store.no_games_in_collection"),
                _ => t("manage.mod_store.no_games"),
            };
            return root
                .child(
                    div()
                        .p_6()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(empty_msg),
                )
                .into_any_element();
        }

        let body = match self.sub_view {
            ModStoreSubView::Catalog => self.render_catalog(window, cx),
            ModStoreSubView::Installed => div()
                .id("mod-store-installed-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .child(self.render_installed(window, cx))
                .into_any_element(),
            ModStoreSubView::Config => div()
                .id("mod-store-config-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .child(self.render_config_editor(window, cx))
                .into_any_element(),
        };
        root.child(body).into_any_element()
    }
}
