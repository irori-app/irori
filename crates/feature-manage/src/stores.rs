//! Unified Stores & Accounts hub ([`Route::Stores`](irori_ui::Route::Stores)):
//! capsule pill tabs for Stores (connected accounts, storefront links, add a
//! store, third-party launchers, and turned-off opt-in stores), Deals (Free to
//! claim, regional deals, global search), News (unified My games feed), and
//! Recomp (native PC ports and recompilations).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};
use irori_core::{GameId, Runner};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::surface::hairline_color;

use crate::accounts::AccountsView;
use crate::common::{segmented_pill, segmented_track};
use crate::deals::DealsSection;
use crate::mod_store::ModStoreSection;
use crate::news::NewsSection;
use crate::recomps::RecompsSection;

/// A store's website.
pub(crate) struct StoreSite {
    pub url: &'static str,
    pub blurb: SharedString,
}

pub(crate) fn store_site(runner: Runner) -> Option<StoreSite> {
    Some(match runner {
        Runner::Legendary => StoreSite {
            url: "https://store.epicgames.com/",
            blurb: t("manage.stores.blurb.epic"),
        },
        Runner::Gog => StoreSite {
            url: "https://www.gog.com/",
            blurb: t("manage.stores.blurb.gog"),
        },
        Runner::Nile => StoreSite {
            url: "https://gaming.amazon.com/",
            blurb: t("manage.stores.blurb.amazon"),
        },
        Runner::Zoom => StoreSite {
            url: "https://www.zoom-platform.com/",
            blurb: t("manage.stores.blurb.zoom"),
        },
        Runner::Itch => StoreSite {
            url: "https://itch.io/",
            blurb: t("manage.stores.blurb.itch"),
        },
        Runner::GameJolt => StoreSite {
            url: "https://gamejolt.com/",
            blurb: t("manage.stores.blurb.gamejolt"),
        },
        Runner::Xbox => StoreSite {
            url: "https://www.xbox.com/games/store",
            blurb: t("manage.stores.blurb.xbox"),
        },
        Runner::Psn => StoreSite {
            url: "https://store.playstation.com/",
            blurb: t("manage.stores.blurb.psn"),
        },
        // Steam's games come from its own client and store opens in the browser.
        Runner::Steam
        | Runner::Sideload
        | Runner::Emulation
        | Runner::Launchers
        | Runner::Recomp => {
            return None;
        }
    })
}

pub(crate) fn website_url_and_blurb(runner: Runner) -> Option<(&'static str, SharedString)> {
    if runner == Runner::Steam {
        return Some((
            "https://store.steampowered.com/",
            t("manage.stores.blurb.steam"),
        ));
    }
    store_site(runner).map(|s| (s.url, s.blurb))
}

/// Open `runner`'s storefront home page in the user's default browser.
pub fn open_store_in_browser(runner: Runner, cx: &mut gpui_kit::App) {
    if let Some((url, _)) = website_url_and_blurb(runner)
        && let Some(valid) = irori_ui::web_url(url)
    {
        cx.open_url(&valid);
    }
}

/// Whether the user wants deals on the Stores page (`iroriDeals`).
fn deals_shown(cx: &gpui_kit::App) -> bool {
    models(cx).settings.read(cx).app.deals
}

/// Whether the user wants news on the Stores page (`iroriNews`).
fn news_shown(cx: &gpui_kit::App) -> bool {
    models(cx).settings.read(cx).app.news
}

/// Whether the user wants the Recomp tab on the Stores page (`iroriRecomps`).
fn recomps_shown(cx: &gpui_kit::App) -> bool {
    models(cx).settings.read(cx).app.recomps
}

/// Whether the user wants the PC Mod Store tab on the Stores page (`iroriModStore`).
fn mod_store_shown(cx: &gpui_kit::App) -> bool {
    models(cx).settings.read(cx).app.mod_store
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StoresTab {
    Stores,
    Deals,
    News,
    Recomp,
    Mods,
}

impl StoresTab {
    fn selector(self) -> &'static str {
        match self {
            StoresTab::Stores => "stores-tab-stores",
            StoresTab::Deals => "stores-tab-deals",
            StoresTab::News => "stores-tab-news",
            StoresTab::Recomp => "stores-tab-recomp",
            StoresTab::Mods => "stores-tab-mods",
        }
    }

    fn label(self) -> SharedString {
        match self {
            StoresTab::Stores => t("manage.stores.tab.stores"),
            StoresTab::Deals => t("manage.stores.tab.deals"),
            StoresTab::News => t("manage.stores.tab.news"),
            StoresTab::Recomp => t("manage.stores.tab.recomp"),
            StoresTab::Mods => t("manage.stores.tab.mods"),
        }
    }

    fn icon(self) -> IconName {
        match self {
            StoresTab::Stores => IconName::Store,
            StoresTab::Deals => IconName::Tag,
            StoresTab::News => IconName::Newspaper,
            StoresTab::Recomp => IconName::Cpu,
            StoresTab::Mods => IconName::Puzzle,
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "stores" | "accounts" => Some(StoresTab::Stores),
            "deals" => Some(StoresTab::Deals),
            "news" => Some(StoresTab::News),
            "recomp" | "recomps" => Some(StoresTab::Recomp),
            "mods" | "mod-store" => Some(StoresTab::Mods),
            _ => None,
        }
    }
}

struct StoresTabRequest {
    tab: StoresTab,
    game: Option<GameId>,
    runner: Option<Runner>,
    launcher: Option<irori_launchers::LauncherKind>,
    deals_wishlist: bool,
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

/// Request that [`StoresView`] select a specific tab (`"stores"`, `"deals"`,
/// `"news"`, `"recomp"`, or `"mods"`), used by `irori://stores/<tab>`,
/// `irori://accounts`, and shortcuts.
pub fn request_stores_tab(tab: &str, cx: &mut gpui_kit::App) {
    let (tab_key, deals_wishlist) = if tab.eq_ignore_ascii_case("deals/wishlist") {
        ("deals", true)
    } else {
        (tab, false)
    };
    let Some(parsed) = StoresTab::parse(tab_key) else {
        return;
    };
    let sig = tab_signal(cx);
    sig.update(cx, |pending, cx| {
        *pending = Some(StoresTabRequest {
            tab: parsed,
            game: None,
            runner: None,
            launcher: None,
            deals_wishlist,
        });
        cx.notify();
    });
}

/// Open `Stores > Stores` pre-selected on `runner` (for example `Runner::Steam`
/// from the Game Page's macOS Steam bottle CTA).
pub fn request_store_runner(runner: Runner, cx: &mut gpui_kit::App) {
    let sig = tab_signal(cx);
    sig.update(cx, |pending, cx| {
        *pending = Some(StoresTabRequest {
            tab: StoresTab::Stores,
            game: None,
            runner: Some(runner),
            launcher: None,
            deals_wishlist: false,
        });
        cx.notify();
    });
}

/// Open `Stores > Stores` pre-selected on a PC launcher (`Battle.net`, `EA app`,
/// `Ubisoft Connect`, or `Rockstar Games`).
pub(crate) fn request_store_launcher(
    launcher: irori_launchers::LauncherKind,
    cx: &mut gpui_kit::App,
) {
    let sig = tab_signal(cx);
    sig.update(cx, |pending, cx| {
        *pending = Some(StoresTabRequest {
            tab: StoresTab::Stores,
            game: None,
            runner: None,
            launcher: Some(launcher),
            deals_wishlist: false,
        });
        cx.notify();
    });
}

/// Open `Stores > Mods` optionally pre-filtered to a specific game.
pub fn request_mod_store(game: Option<GameId>, cx: &mut gpui_kit::App) {
    let sig = tab_signal(cx);
    sig.update(cx, |pending, cx| {
        *pending = Some(StoresTabRequest {
            tab: StoresTab::Mods,
            game,
            runner: None,
            launcher: None,
            deals_wishlist: false,
        });
        cx.notify();
    });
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
    deals: Option<Entity<DealsSection>>,
    /// Built lazily when the user opens the News tab while `iroriNews` is on.
    news: Option<Entity<NewsSection>>,
    /// Built lazily only when the user clicks the Recomp tab while
    /// `iroriRecomps` is on, keeping startup and other tabs zero-network.
    recomps: Option<Entity<RecompsSection>>,
    /// Built lazily only when the user opens `Stores > Mods` while
    /// `iroriModStore` is on.
    mod_store: Option<Entity<ModStoreSection>>,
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
                this.show_deals(cx);
                this.show_news(cx);
                this.sync_recomps(cx);
                this.sync_mod_store(cx);
            }),
            cx.observe_in(&sig, window, |this, sig, window, cx| {
                if let Some(req) = sig.update(cx, |p, _| p.take()) {
                    this.select_tab_with_target(
                        req.tab,
                        req.game,
                        req.runner,
                        req.launcher,
                        req.deals_wishlist,
                        window,
                        cx,
                    );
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
            _subscriptions: subscriptions,
        };
        if let Some(req) = sig.update(cx, |p, _| p.take()) {
            this.select_tab_with_target(
                req.tab,
                req.game,
                req.runner,
                req.launcher,
                req.deals_wishlist,
                window,
                cx,
            );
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
        self.select_tab_with_target(tab, None, None, None, false, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn select_tab_with_target(
        &mut self,
        tab: StoresTab,
        game: Option<GameId>,
        runner: Option<Runner>,
        launcher: Option<irori_launchers::LauncherKind>,
        deals_wishlist: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let allowed = match tab {
            StoresTab::Stores => true,
            StoresTab::Deals => deals_shown(cx),
            StoresTab::News => news_shown(cx),
            StoresTab::Recomp => recomps_shown(cx),
            StoresTab::Mods => mod_store_shown(cx),
        };
        if !allowed {
            return;
        }
        let prev = self.tab;
        if prev != tab {
            self.evict_tab(prev, window, cx);
        }
        self.tab = tab;
        match tab {
            StoresTab::Stores => {
                if let Some(runner) = runner {
                    self.accounts
                        .update(cx, |a, cx| a.select_store_runner(runner, cx));
                } else if let Some(launcher) = launcher {
                    self.accounts
                        .update(cx, |a, cx| a.select_wine_launcher(launcher, cx));
                }
            }
            StoresTab::Deals => {
                self.ensure_deals(window, cx);
                if deals_wishlist && let Some(deals) = &self.deals {
                    deals.update(cx, |d, cx| d.open_wishlist(window, cx));
                }
            }
            StoresTab::News => self.ensure_news(window, cx),
            StoresTab::Recomp => self.ensure_recomps(window, cx),
            StoresTab::Mods => self.ensure_mod_store(game, window, cx),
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
                    deals.update(cx, |d, cx| d.clear_image_cache(window, cx));
                    drop(deals);
                }
                crate::deals::clear_deals_cache(cx);
                irori_extras::anticheat::clear_cache();
                irori_core::util::release_freed_memory();
            }
            StoresTab::News => {
                if let Some(news) = self.news.take() {
                    news.update(cx, |n, cx| n.clear_image_cache(window, cx));
                    drop(news);
                }
                irori_ui::rich_text::clear_caches();
                irori_ui::rich_text::clear_image_caches_in(window, cx);
                irori_core::util::release_freed_memory();
            }
            StoresTab::Recomp => {
                if let Some(recomps) = self.recomps.take() {
                    recomps.update(cx, |r, cx| r.clear_image_cache(window, cx));
                    drop(recomps);
                }
                if let Some(store) = crate::recomps::recomp_store(cx) {
                    store.clear_catalog_cache();
                }
                irori_core::util::release_freed_memory();
            }
            StoresTab::Mods => {
                if let Some(mods) = self.mod_store.take() {
                    mods.update(cx, |m, cx| m.clear_image_cache(window, cx));
                    drop(mods);
                }
                irori_ui::rich_text::clear_caches();
                irori_ui::rich_text::clear_image_caches_in(window, cx);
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

    fn ensure_deals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if deals_shown(cx) && self.deals.is_none() {
            self.deals = Some(cx.new(|cx| DealsSection::embedded(window, cx)));
        }
    }

    fn ensure_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if news_shown(cx) && self.news.is_none() {
            self.news = Some(cx.new(|cx| NewsSection::embedded(window, cx)));
        }
    }

    /// Drops the lazy Recomp section when `iroriRecomps` is turned off.
    fn sync_recomps(&mut self, cx: &mut Context<Self>) {
        if !recomps_shown(cx) {
            let changed = self.recomps.take().is_some() || self.tab == StoresTab::Recomp;
            if let Some(store) = crate::recomps::recomp_store(cx) {
                store.clear_catalog_cache();
            }
            if self.tab == StoresTab::Recomp {
                self.tab = StoresTab::Stores;
            }
            if changed {
                cx.notify();
            }
        } else {
            cx.notify();
        }
    }

    fn ensure_recomps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if recomps_shown(cx) && self.recomps.is_none() {
            self.recomps = Some(cx.new(|cx| RecompsSection::new(window, cx)));
        }
    }

    fn sync_mod_store(&mut self, cx: &mut Context<Self>) {
        if !mod_store_shown(cx) {
            let changed = self.mod_store.take().is_some() || self.tab == StoresTab::Mods;
            if self.tab == StoresTab::Mods {
                self.tab = StoresTab::Stores;
            }
            if changed {
                cx.notify();
            }
        } else {
            cx.notify();
        }
    }

    fn ensure_mod_store(
        &mut self,
        game: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !mod_store_shown(cx) {
            return;
        }
        if let Some(existing) = &self.mod_store {
            if let Some(gid) = game {
                existing.update(cx, |m, cx| m.select_game(gid, window, cx));
            }
        } else {
            let mods = cx.new(|cx| ModStoreSection::new(game, window, cx));
            self._subscriptions
                .push(cx.observe(&mods, |_, _, cx| cx.notify()));
            self.mod_store = Some(mods);
        }
    }

    /// Drops the lazy deals section when `iroriDeals` turns off and updates tabs.
    fn show_deals(&mut self, cx: &mut Context<Self>) {
        if !deals_shown(cx) {
            self.deals = None;
            if self.tab == StoresTab::Deals {
                self.tab = StoresTab::Stores;
            }
        }
        cx.notify();
    }

    /// Drops the News section when `iroriNews` turns off and updates tabs.
    fn show_news(&mut self, cx: &mut Context<Self>) {
        if !news_shown(cx) {
            self.news = None;
            if self.tab == StoresTab::News {
                self.tab = StoresTab::Stores;
            }
        }
        cx.notify();
    }

    fn tabs(&self, cx: &gpui_kit::App) -> Vec<StoresTab> {
        let mut tabs = Vec::with_capacity(5);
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
        tabs
    }
}

impl Render for StoresView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs(cx);
        let hairline = hairline_color(cx);
        let (primary, muted, summary_bg) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.muted_foreground,
                theme.secondary.opacity(0.5),
            )
        };
        let body: AnyElement = match self.tab {
            StoresTab::Stores => self.accounts.clone().into_any_element(),
            StoresTab::Deals => match &self.deals {
                Some(deals) => deals.clone().into_any_element(),
                None => div().into_any_element(),
            },
            StoresTab::News => match &self.news {
                Some(news) => news.clone().into_any_element(),
                None => div().into_any_element(),
            },
            StoresTab::Recomp => match &self.recomps {
                Some(recomps) => recomps.clone().into_any_element(),
                None => div().into_any_element(),
            },
            StoresTab::Mods => match &self.mod_store {
                Some(mods) => mods.clone().into_any_element(),
                None => div().into_any_element(),
            },
        };

        let mut actions: Vec<AnyElement> = Vec::new();
        if self.tab == StoresTab::Stores {
            let state = self.accounts.read(cx).header_state();
            if let Some(summary) = state.summary {
                actions.push(
                    div()
                        .debug_selector(|| "accounts-summary".into())
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .bg(summary_bg)
                        .border_1()
                        .border_color(hairline)
                        .text_xs()
                        .font_medium()
                        .text_color(muted)
                        .child(summary)
                        .into_any_element(),
                );
            }
            if !state.connected_runners.is_empty() {
                let runners = state.connected_runners;
                actions.push(
                    Button::new("accounts-sync-all")
                        .debug_selector(|| "accounts-sync-all".into())
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.accounts.sync_all"))
                        .loading(state.syncing_all)
                        .disabled(!state.online || state.syncing_all)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.accounts.update(cx, |a, cx| a.refresh_all(window, cx));
                        }))
                        .into_any_element(),
                );
                actions.push(
                    Button::new("accounts-disconnect-all")
                        .debug_selector(|| "accounts-disconnect-all".into())
                        .small()
                        .ghost()
                        .rounded_full()
                        .icon(IconName::Unlink)
                        .label(t("manage.accounts.disconnect_all"))
                        .loading(state.disconnecting_all)
                        .disabled(state.disconnecting_all)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let runners = runners.clone();
                            this.accounts
                                .update(cx, |a, cx| a.confirm_disconnect_all(runners, window, cx));
                        }))
                        .into_any_element(),
                );
            }
        } else if self.tab == StoresTab::Deals
            && let Some(deals) = &self.deals
        {
            actions.extend(deals.read(cx).render_hub_actions(window, cx));
        } else if self.tab == StoresTab::News
            && let Some(news) = &self.news
        {
            actions.extend(NewsSection::render_hub_subtabs(news, cx));
        } else if self.tab == StoresTab::Recomp
            && let Some(recomps) = &self.recomps
        {
            actions.extend(RecompsSection::render_hub_actions(recomps, cx));
        } else if self.tab == StoresTab::Mods
            && let Some(mods) = &self.mod_store
        {
            actions.extend(ModStoreSection::render_hub_actions(mods, cx));
        }

        let current_tab = self.tab;
        let tab_bar = (tabs.len() > 1).then(|| {
            segmented_track(cx)
                .id("stores-tabs")
                .debug_selector(|| "stores-tabs".into())
                .flex_wrap()
                .children(tabs.iter().map(|&tab| {
                    let selected = tab == current_tab;
                    let selector = tab.selector();
                    segmented_pill(selector, selected, primary, cx)
                        .debug_selector(move || selector.to_string())
                        .px_3()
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
                .border_color(hairline)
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
