//! Unified Stores & Accounts hub ([`Route::Stores`](irori_ui::Route::Stores)):
//! capsule pill tabs for Stores (connected accounts, storefront links, add a
//! store, third-party launchers, and turned-off opt-in stores), Deals (Free to
//! claim, regional deals, global search), News (unified My games feed), and
//! Recomp (native PC ports and recompilations).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};
use irori_core::{GameId, Runner};
use irori_ui::hooks::{CacheableTabHandle, DealsTabHandle, ModCollectionRef, ModStoreTabHandle};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::theme::UiColors;

use crate::accounts::AccountsView;
use crate::common::{segmented_pill, segmented_track};

mod sites;
mod visibility;

pub use sites::open_store_in_browser;
pub(crate) use sites::{store_site, website_url_and_blurb};

/// Whether the user wants deals on the Stores page (`iroriDeals`).
fn deals_shown(cx: &gpui_kit::App) -> bool {
    models(cx).settings.read(cx).app.deals && irori_ui::hooks::has_discover(cx)
}

/// Whether the user wants news on the Stores page (`iroriNews`).
fn news_shown(cx: &gpui_kit::App) -> bool {
    models(cx).settings.read(cx).app.news && irori_ui::hooks::has_discover(cx)
}

/// Whether the user wants the Recomp tab on the Stores page (`iroriRecomps`).
fn recomps_shown(cx: &gpui_kit::App) -> bool {
    models(cx).settings.read(cx).app.recomps && irori_ui::hooks::has_recomps(cx)
}

/// Whether the user wants the PC Mod Store tab on the Stores page (`iroriModStore`).
fn mod_store_shown(cx: &gpui_kit::App) -> bool {
    models(cx).settings.read(cx).app.mod_store && irori_ui::hooks::has_mod_store(cx)
}

/// Whether the Addons / Extensions tab is available on the Stores page.
fn addons_shown(cx: &gpui_kit::App) -> bool {
    irori_ui::hooks::addons::has_addons(cx)
}

/// Which optional sub-tabs on the Stores hub are currently enabled and wired.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoresTabsAvailable {
    pub deals: bool,
    pub news: bool,
    pub recomp: bool,
    pub mods: bool,
}

/// Snapshot of optional `StoresView` tabs available under current settings and hooks.
pub fn stores_tabs_available(cx: &gpui_kit::App) -> StoresTabsAvailable {
    StoresTabsAvailable {
        deals: deals_shown(cx),
        news: news_shown(cx),
        recomp: recomps_shown(cx),
        mods: mod_store_shown(cx),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StoresTab {
    Stores,
    Deals,
    News,
    Recomp,
    Mods,
    Addons,
}

impl StoresTab {
    fn selector(self) -> &'static str {
        match self {
            StoresTab::Stores => "stores-tab-stores",
            StoresTab::Deals => "stores-tab-deals",
            StoresTab::News => "stores-tab-news",
            StoresTab::Recomp => "stores-tab-recomp",
            StoresTab::Mods => "stores-tab-mods",
            StoresTab::Addons => "stores-tab-addons",
        }
    }

    fn label(self) -> SharedString {
        match self {
            StoresTab::Stores => t("manage.stores.tab.stores"),
            StoresTab::Deals => t("manage.stores.tab.deals"),
            StoresTab::News => t("manage.stores.tab.news"),
            StoresTab::Recomp => t("manage.stores.tab.recomp"),
            StoresTab::Mods => t("manage.stores.tab.mods"),
            StoresTab::Addons => t("manage.stores.tab.addons"),
        }
    }

    fn icon(self) -> IconName {
        match self {
            StoresTab::Stores => IconName::Store,
            StoresTab::Deals => IconName::Tag,
            StoresTab::News => IconName::Newspaper,
            StoresTab::Recomp => IconName::Cpu,
            StoresTab::Mods => IconName::Puzzle,
            StoresTab::Addons => IconName::Package,
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "stores" | "accounts" => Some(StoresTab::Stores),
            "deals" => Some(StoresTab::Deals),
            "news" => Some(StoresTab::News),
            "recomp" | "recomps" => Some(StoresTab::Recomp),
            "mods" | "mod-store" => Some(StoresTab::Mods),
            "addons" | "extensions" | "packs" => Some(StoresTab::Addons),
            _ => None,
        }
    }
}

struct StoresTabRequest {
    tab: StoresTab,
    game: Option<GameId>,
    collection: Option<ModCollectionRef>,
    configs: Option<irori_ui::hooks::manage::ModConfigTarget>,
    runner: Option<Runner>,
    launcher: Option<irori_ui::store_ports::launchers::LauncherKind>,
    xbox_app: bool,
    deals_wishlist: bool,
}

impl StoresTabRequest {
    fn for_tab(tab: StoresTab) -> Self {
        Self {
            tab,
            game: None,
            collection: None,
            configs: None,
            runner: None,
            launcher: None,
            xbox_app: false,
            deals_wishlist: false,
        }
    }
}

struct StoresTabSignal(Entity<Option<StoresTabRequest>>);
impl gpui_kit::Global for StoresTabSignal {}

fn tab_signal(cx: &mut gpui_kit::App) -> Entity<Option<StoresTabRequest>> {
    if let Some(h) = cx.try_global::<StoresTabSignal>() {
        return h.0.clone();
    }
    let entity = cx.new(|_| None);
    cx.set_global(StoresTabSignal(entity.clone()));
    entity
}

fn post_tab_request(req: StoresTabRequest, cx: &mut gpui_kit::App) {
    tab_signal(cx).update(cx, |pending, cx| {
        *pending = Some(req);
        cx.notify();
    });
}

/// Request that [`StoresView`] select a specific tab (`"stores"`, `"deals"`,
/// `"news"`, `"recomp"`, `"mods"`, or `"addons"`), used by
/// `irori://stores/<tab>`, `irori://accounts`, palette actions, and shortcuts.
pub fn request_stores_tab(tab: &str, cx: &mut gpui_kit::App) {
    let (tab_key, deals_wishlist) = if tab.eq_ignore_ascii_case("deals/wishlist") {
        ("deals", true)
    } else {
        (tab, false)
    };
    let Some(parsed) = StoresTab::parse(tab_key) else {
        return;
    };
    post_tab_request(
        StoresTabRequest {
            deals_wishlist,
            ..StoresTabRequest::for_tab(parsed)
        },
        cx,
    );
}

/// Open `Stores > Stores` pre-selected on `runner` (for example `Runner::Steam`
/// from the Game Page's macOS Steam bottle CTA).
pub fn request_store_runner(runner: Runner, cx: &mut gpui_kit::App) {
    post_tab_request(
        StoresTabRequest {
            runner: Some(runner),
            ..StoresTabRequest::for_tab(StoresTab::Stores)
        },
        cx,
    );
}

/// Open `Stores > Stores` pre-selected on a PC launcher (`Battle.net`, `EA app`,
/// `Ubisoft Connect`, or `Rockstar Games`).
pub fn request_store_launcher(
    launcher: irori_ui::store_ports::launchers::LauncherKind,
    cx: &mut gpui_kit::App,
) {
    post_tab_request(
        StoresTabRequest {
            launcher: Some(launcher),
            ..StoresTabRequest::for_tab(StoresTab::Stores)
        },
        cx,
    );
}

/// Open `Stores > Stores` pre-selected on the Windows Xbox app / Microsoft Store source.
pub fn request_store_xbox_app(cx: &mut gpui_kit::App) {
    post_tab_request(
        StoresTabRequest {
            xbox_app: true,
            ..StoresTabRequest::for_tab(StoresTab::Stores)
        },
        cx,
    );
}

/// Open `Stores > Mods` optionally pre-filtered to a specific game.
pub fn request_mod_store(game: Option<GameId>, cx: &mut gpui_kit::App) {
    post_tab_request(
        StoresTabRequest {
            game,
            ..StoresTabRequest::for_tab(StoresTab::Mods)
        },
        cx,
    );
}

/// Open `Stores > Mods` directly on a Nexus Mods Collection preview.
pub fn request_mod_store_collection(col: ModCollectionRef, cx: &mut gpui_kit::App) {
    post_tab_request(
        StoresTabRequest {
            collection: Some(col),
            ..StoresTabRequest::for_tab(StoresTab::Mods)
        },
        cx,
    );
}

/// Request `Stores > Mods` for `game` and navigate to `Route::Stores`.
pub fn open_mod_store(game: GameId, _window: &mut Window, cx: &mut gpui_kit::App) {
    request_mod_store(Some(game), cx);
    irori_ui::navigate(irori_ui::Route::Stores, cx);
}

/// Open a mod's configuration without dropping an editor draft from another game.
pub fn open_mod_configs(
    target: irori_ui::hooks::manage::ModConfigTarget,
    _w: &mut Window,
    cx: &mut gpui_kit::App,
) {
    post_tab_request(
        StoresTabRequest {
            configs: Some(target),
            ..StoresTabRequest::for_tab(StoresTab::Mods)
        },
        cx,
    );
    irori_ui::navigate(irori_ui::Route::Stores, cx);
}

/// Request `Stores > Mods` on `col` and navigate to `Route::Stores`.
pub fn open_mod_store_collection(
    col: ModCollectionRef,
    _window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    request_mod_store_collection(col, cx);
    irori_ui::navigate(irori_ui::Route::Stores, cx);
}

/// Lightweight metadata preserved across event-driven [`StoresView`] evictions
/// so returning to `Route::Stores` reopens the user's last active tab without
/// retaining heavy Deals/News/Recomp/Mods payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoresMemory {
    tab: StoresTab,
}

impl Default for StoresMemory {
    fn default() -> Self {
        Self {
            tab: StoresTab::Stores,
        }
    }
}

/// Store accounts, storefronts, external launchers, deals, news, and PC
/// recompilations under capsule tabs.
pub struct StoresView {
    tab: StoresTab,
    accounts: Entity<AccountsView>,
    /// Built lazily when the user opens the Deals tab while `iroriDeals` is on,
    /// so nothing is allocated or fetched until the user visits Deals.
    deals: Option<DealsTabHandle>,
    /// Built lazily when the user opens the News tab while `iroriNews` is on.
    news: Option<CacheableTabHandle>,
    /// Built lazily only when the user clicks the Recomp tab while
    /// `iroriRecomps` is on, keeping startup and other tabs zero-network.
    recomps: Option<CacheableTabHandle>,
    /// Built lazily only when the user opens `Stores > Mods` while
    /// `iroriModStore` is on.
    mod_store: Option<ModStoreTabHandle>,
    /// Built lazily only when the user opens `Stores > Addons` while addons
    /// hooks are wired.
    addons: Option<CacheableTabHandle>,
    _subscriptions: Vec<Subscription>,
}

impl StoresView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_memory(None, window, cx)
    }

    pub fn new_with_memory(
        memory: Option<StoresMemory>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let m = models(cx).clone();
        let sig = tab_signal(cx);
        let launchers = cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx));
        let accounts = cx.new(|cx| AccountsView::new_embedded(launchers, window, cx));
        let subscriptions = vec![
            cx.observe(&accounts, |_, _, cx| cx.notify()),
            cx.observe_in(&m.settings, window, |this, _, _, cx| {
                this.sync_tabs(cx);
            }),
            cx.observe_in(&sig, window, |this, sig, window, cx| {
                if let Some(req) = sig.update(cx, |p, _| p.take()) {
                    this.select_tab_with_target(req, window, cx);
                }
            }),
        ];
        let mut this = Self {
            tab: StoresTab::Stores,
            accounts,
            deals: None,
            news: None,
            recomps: None,
            mod_store: None,
            addons: None,
            _subscriptions: subscriptions,
        };
        if let Some(req) = sig.update(cx, |p, _| p.take()) {
            this.select_tab_with_target(req, window, cx);
        } else if let Some(mem) = memory
            && mem.tab != StoresTab::Stores
        {
            this.select_tab(mem.tab, window, cx);
        }
        this
    }

    /// Snapshot lightweight tab state before dropping this view on route leave.
    pub fn snapshot_memory(&self) -> StoresMemory {
        StoresMemory { tab: self.tab }
    }

    fn select_tab(&mut self, tab: StoresTab, window: &mut Window, cx: &mut Context<Self>) {
        self.select_tab_with_target(StoresTabRequest::for_tab(tab), window, cx);
    }

    fn select_tab_with_target(
        &mut self,
        req: StoresTabRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = req.tab;
        let allowed = match tab {
            StoresTab::Stores => true,
            StoresTab::Deals => deals_shown(cx),
            StoresTab::News => news_shown(cx),
            StoresTab::Recomp => recomps_shown(cx),
            StoresTab::Mods => mod_store_shown(cx),
            StoresTab::Addons => addons_shown(cx),
        };
        if !allowed {
            return;
        }
        if self.tab != tab {
            self.evict_tab(self.tab, window, cx);
        }
        self.tab = tab;
        match tab {
            StoresTab::Stores => {
                if let Some(runner) = req.runner {
                    self.accounts
                        .update(cx, |a, cx| a.select_store_runner(runner, cx));
                } else if let Some(launcher) = req.launcher {
                    self.accounts
                        .update(cx, |a, cx| a.select_wine_launcher(launcher, cx));
                } else if req.xbox_app {
                    self.accounts.update(cx, |a, cx| a.select_xbox_app(cx));
                }
            }
            StoresTab::Deals => {
                if self.deals.is_none() {
                    self.deals = irori_ui::hooks::deals_tab(window, cx);
                }
                if req.deals_wishlist
                    && let Some(deals) = &self.deals
                {
                    (deals.open_wishlist)(window, cx);
                }
            }
            StoresTab::News => {
                if self.news.is_none() {
                    self.news = irori_ui::hooks::news_tab(window, cx);
                }
            }
            StoresTab::Recomp => {
                if self.recomps.is_none() {
                    self.recomps = irori_ui::hooks::recomps_tab(window, cx);
                }
            }
            StoresTab::Mods => {
                if let Some(existing) = &self.mod_store {
                    if let Some(target) = req.configs {
                        (existing.open_configs)(target, window, cx);
                    } else if let Some(gid) = req.game {
                        (existing.select_game)(gid, window, cx);
                    }
                    if let Some(col) = req.collection {
                        (existing.open_collection)(col, window, cx);
                    }
                } else if let Some(mods) = irori_ui::hooks::mod_store_tab(
                    req.game
                        .or_else(|| req.configs.as_ref().map(|(id, _)| id.clone())),
                    window,
                    cx,
                ) {
                    if let Some(target) = req.configs {
                        (mods.open_configs)(target, window, cx);
                    }
                    if let Some(col) = req.collection {
                        (mods.open_collection)(col, window, cx);
                    }
                    let this = cx.entity().downgrade();
                    let sub = (mods.observe)(
                        Rc::new(move |cx| {
                            drop(this.update(cx, |_, cx| cx.notify()));
                        }),
                        cx,
                    );
                    self._subscriptions.push(sub);
                    self.mod_store = Some(mods);
                }
            }
            StoresTab::Addons => {
                if self.addons.is_none() {
                    self.addons = irori_ui::hooks::addons::extensions_manage_tab(window, cx)
                        .or_else(|| {
                            let local = cx.new(|cx| {
                                let mut panel = irori_ui_dialogs::local_addons::Addons::default();
                                panel.refresh(window, cx);
                                panel
                            });
                            Some(CacheableTabHandle {
                                view: local.into(),
                                clear_image_cache: Rc::new(|_, _| {}),
                                render_hub_actions: Rc::new(|_, _| Vec::new()),
                            })
                        });
                }
            }
        }
        cx.notify();
    }

    /// Clear decoded images, drop the inactive sub-tab entity, and purge its
    /// auxiliary caches before another heavy sub-tab is built so Deals, News,
    /// Recomp, and Mods never stack in RAM simultaneously.
    fn evict_tab(&mut self, tab: StoresTab, window: &mut Window, cx: &mut Context<Self>) {
        match tab {
            StoresTab::Stores => {}
            StoresTab::Deals => {
                if let Some(deals) = self.deals.take() {
                    (deals.clear_image_cache)(window, cx);
                    drop(deals);
                }
                irori_ui::hooks::clear_deals_cache(cx);
                irori_core::util::release_freed_memory();
            }
            StoresTab::News => {
                if let Some(news) = self.news.take() {
                    (news.clear_image_cache)(window, cx);
                    drop(news);
                }
                irori_ui_dialogs::rich_text::clear_caches();
                irori_ui_dialogs::rich_text::clear_image_caches_in(window, cx);
                irori_core::util::release_freed_memory();
            }
            StoresTab::Recomp => {
                if let Some(recomps) = self.recomps.take() {
                    (recomps.clear_image_cache)(window, cx);
                    drop(recomps);
                }
                if let Some(store) = irori_ui::store_ports::recomp_port(cx) {
                    store.clear_catalog_cache();
                }
                irori_core::util::release_freed_memory();
            }
            StoresTab::Mods => {
                if let Some(mods) = self.mod_store.take() {
                    (mods.clear_image_cache)(window, cx);
                    drop(mods);
                }
                irori_ui_dialogs::rich_text::clear_caches();
                irori_ui_dialogs::rich_text::clear_image_caches_in(window, cx);
                irori_core::util::release_freed_memory();
            }
            StoresTab::Addons => {
                if let Some(addons) = self.addons.take() {
                    (addons.clear_image_cache)(window, cx);
                    drop(addons);
                }
                irori_core::util::release_freed_memory();
            }
        }
    }

    /// Release decoded images and inactive sub-tabs when leaving `Route::Stores`.
    pub fn clear_inactive_caches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for tab in [
            StoresTab::Deals,
            StoresTab::News,
            StoresTab::Recomp,
            StoresTab::Mods,
            StoresTab::Addons,
        ] {
            self.evict_tab(tab, window, cx);
        }
    }

    fn step_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.tabs(cx);
        if tabs.len() <= 1 {
            return;
        }
        let idx = tabs.iter().position(|&t| t == self.tab).unwrap_or(0);
        let len = tabs.len();
        let next = if delta >= 0 {
            (idx + 1) % len
        } else {
            (idx + len - 1) % len
        };
        if let Some(&target) = tabs.get(next) {
            self.select_tab(target, window, cx);
        }
    }

    fn sync_tabs(&mut self, cx: &mut Context<Self>) {
        if !deals_shown(cx) {
            self.deals = None;
            if self.tab == StoresTab::Deals {
                self.tab = StoresTab::Stores;
            }
        }
        if !news_shown(cx) {
            self.news = None;
            if self.tab == StoresTab::News {
                self.tab = StoresTab::Stores;
            }
        }
        if !recomps_shown(cx) {
            self.recomps = None;
            if let Some(store) = irori_ui::store_ports::recomp_port(cx) {
                store.clear_catalog_cache();
            }
            if self.tab == StoresTab::Recomp {
                self.tab = StoresTab::Stores;
            }
        }
        if !mod_store_shown(cx) {
            self.mod_store = None;
            if self.tab == StoresTab::Mods {
                self.tab = StoresTab::Stores;
            }
        }
        if !addons_shown(cx) {
            self.addons = None;
            if self.tab == StoresTab::Addons {
                self.tab = StoresTab::Stores;
            }
        }
        cx.notify();
    }

    fn tabs(&self, cx: &gpui_kit::App) -> Vec<StoresTab> {
        let mut tabs = Vec::with_capacity(6);
        tabs.push(StoresTab::Stores);
        if deals_shown(cx) {
            tabs.push(StoresTab::Deals);
        }
        if news_shown(cx) {
            tabs.push(StoresTab::News);
        }
        if recomps_shown(cx) {
            tabs.push(StoresTab::Recomp);
        }
        if mod_store_shown(cx) {
            tabs.push(StoresTab::Mods);
        }
        if addons_shown(cx) {
            tabs.push(StoresTab::Addons);
        }
        tabs
    }
}

impl Render for StoresView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs(cx);
        let c = UiColors::of(cx);
        let body: AnyElement = match self.tab {
            StoresTab::Stores => self.accounts.clone().into_any_element(),
            StoresTab::Deals => self.deals.as_ref().map_or_else(
                || div().into_any_element(),
                |e| e.view.clone().into_any_element(),
            ),
            StoresTab::News => self.news.as_ref().map_or_else(
                || div().into_any_element(),
                |e| e.view.clone().into_any_element(),
            ),
            StoresTab::Recomp => self.recomps.as_ref().map_or_else(
                || div().into_any_element(),
                |e| e.view.clone().into_any_element(),
            ),
            StoresTab::Mods => self.mod_store.as_ref().map_or_else(
                || div().into_any_element(),
                |e| e.view.clone().into_any_element(),
            ),
            StoresTab::Addons => self.addons.as_ref().map_or_else(
                || div().into_any_element(),
                |e| {
                    div()
                        .id("stores-addons-scroll")
                        .debug_selector(|| "stores-addons-scroll".into())
                        .size_full()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .pr_1()
                        .child(e.view.clone())
                        .into_any_element()
                },
            ),
        };

        let mut actions: Vec<AnyElement> = Vec::new();
        if self.tab == StoresTab::Stores {
            actions = self
                .accounts
                .read(cx)
                .header_actions(self.accounts.downgrade());
        } else if self.tab == StoresTab::Deals
            && let Some(deals) = &self.deals
        {
            actions.extend((deals.render_hub_actions)(window, cx));
        } else if self.tab == StoresTab::News
            && let Some(news) = &self.news
        {
            actions.extend((news.render_hub_actions)(window, cx));
        } else if self.tab == StoresTab::Recomp
            && let Some(recomps) = &self.recomps
        {
            actions.extend((recomps.render_hub_actions)(window, cx));
        } else if self.tab == StoresTab::Mods
            && let Some(mods) = &self.mod_store
        {
            actions.extend((mods.render_hub_actions)(window, cx));
        } else if self.tab == StoresTab::Addons
            && let Some(addons) = &self.addons
        {
            actions.extend((addons.render_hub_actions)(window, cx));
        }

        actions.extend(visibility::show_tabs(cx));
        let current_tab = self.tab;
        let tab_bar = (tabs.len() > 1).then(|| {
            segmented_track(cx)
                .id("stores-tabs")
                .debug_selector(|| "stores-tabs".into())
                .flex_wrap()
                .children(tabs.iter().map(|&tab| {
                    let selected = tab == current_tab;
                    let selector = tab.selector();
                    segmented_pill(selector, selected, c.primary, cx)
                        .debug_selector(move || selector.to_string())
                        .px_2p5()
                        .text_sm()
                        .child(Icon::new(tab.icon()).small())
                        .child(tab.label())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_tab(tab, window, cx);
                        }))
                }))
                .into_any_element()
        });

        let trailing_actions = (!actions.is_empty()).then(|| {
            h_flex()
                .debug_selector(|| "stores-header-actions".into())
                .max_w_full()
                .flex_wrap()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .children(actions)
                .into_any_element()
        });

        let header_row = (tab_bar.is_some() || trailing_actions.is_some()).then(|| {
            let only_actions = tab_bar.is_none();
            let has_both = tab_bar.is_some() && trailing_actions.is_some();
            h_flex()
                .debug_selector(|| "stores-header".into())
                .w_full()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .when(only_actions, |row| row.justify_end())
                .when(has_both, |row| row.justify_between())
                .gap_3()
                .pb_3()
                .border_b_1()
                .border_color(c.hairline)
                .children(tab_bar)
                .children(trailing_actions)
                .into_any_element()
        });

        let page = v_flex()
            .id("stores-page")
            .size_full()
            .min_h_0()
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, w, cx| {
                    this.step_tab(-1, w, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::NextTab, w, cx| {
                    this.step_tab(1, w, cx);
                }),
            );

        let body_wrap = div().flex_1().min_h_0().w_full().pb_6().child(body);

        page.px_6()
            .pt_3()
            .gap_3p5()
            .children(header_row)
            .child(body_wrap)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "stores_tests.rs"]
mod tests;
