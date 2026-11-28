//! Storefront hub ([`Route::Stores`](irori_ui::Route::Stores)): two large
//! underlined tabs for Stores (websites, sign-in, and third-party launchers)
//! and Deals (Free to claim, regional deals, global search).

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};
use irori_core::Runner;
use irori_ui::components::PageHeader;
use irori_ui::i18n::t;
use irori_ui::models;

use crate::accounts::{ACCOUNT_STORES, StoreCard, store_cards, store_icon};
use crate::common::{card, card_grid_capped};
use crate::deals::DealsSection;
use crate::login::open_login_dialog;
use crate::news::NewsSection;
use crate::recomps::RecompsSection;
use crate::store_window::open_store_window;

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
        Runner::Xbox => StoreSite {
            url: "https://www.xbox.com/games/store",
            blurb: t("manage.stores.blurb.xbox"),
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

fn website_url_and_blurb(runner: Runner) -> Option<(&'static str, SharedString)> {
    if runner == Runner::Steam {
        return Some((
            "https://store.steampowered.com/",
            t("manage.stores.blurb.steam"),
        ));
    }
    store_site(runner).map(|s| (s.url, s.blurb))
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

/// Narrowest a store card gets before the grid drops a column, in rem.
const MIN_CARD_REM: f32 = 22.;
const MAX_STORE_COLUMNS: u16 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StoresTab {
    Stores,
    Deals,
    News,
    Recomp,
}

impl StoresTab {
    fn id(self) -> &'static str {
        match self {
            StoresTab::Stores => "stores",
            StoresTab::Deals => "deals",
            StoresTab::News => "news",
            StoresTab::Recomp => "recomp",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "stores" => Some(StoresTab::Stores),
            "deals" => Some(StoresTab::Deals),
            "news" => Some(StoresTab::News),
            "recomp" | "recomps" => Some(StoresTab::Recomp),
            _ => None,
        }
    }
}

struct StoresTabSignal(Entity<Option<StoresTab>>);
impl gpui_kit::Global for StoresTabSignal {}

fn tab_signal(cx: &mut gpui_kit::App) -> Entity<Option<StoresTab>> {
    if let Some(h) = cx.try_global::<StoresTabSignal>() {
        return h.0.clone();
    }
    let entity = cx.new(|_| None);
    cx.set_global(StoresTabSignal(entity.clone()));
    entity
}

/// Request that [`StoresView`] select a specific tab (`"stores"`, `"deals"`,
/// `"news"`, or `"recomp"`), used by `irori://stores/<tab>` deep links.
pub fn request_stores_tab(tab: &str, cx: &mut gpui_kit::App) {
    let Some(parsed) = StoresTab::parse(tab) else {
        return;
    };
    let sig = tab_signal(cx);
    sig.update(cx, |pending, cx| {
        *pending = Some(parsed);
        cx.notify();
    });
}

/// Store websites, launchers, deals, news, and PC recompilations under underlined tabs.
pub struct StoresView {
    tab: StoresTab,
    cards: Vec<StoreCard>,
    /// Width of the store cards' grid at the last layout.
    grid_width: Rc<Cell<Pixels>>,
    /// Built only while `iroriDeals` is on, so nothing is asked for while
    /// the user has turned deals off.
    deals: Option<Entity<DealsSection>>,
    /// Built lazily when the user opens the News tab while `iroriNews` is on.
    news: Option<Entity<NewsSection>>,
    /// Built lazily only when the user clicks the Recomp tab while
    /// `iroriRecomps` is on, keeping startup and other tabs zero-network.
    recomps: Option<Entity<RecompsSection>>,
    launchers: Entity<crate::launchers::LaunchersSection>,
    _subscriptions: Vec<Subscription>,
}

impl StoresView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let m = models(cx).clone();
        let sig = tab_signal(cx);
        let subscriptions = vec![
            cx.observe(&m.accounts, |this, _, cx| this.rebuild(cx)),
            cx.observe_in(&m.settings, window, |this, _, window, cx| {
                this.rebuild(cx);
                this.show_deals(window, cx);
                this.show_news(cx);
                this.sync_recomps(cx);
            }),
            cx.observe_in(&sig, window, |this, sig, window, cx| {
                if let Some(tab) = sig.update(cx, |p, _| p.take()) {
                    this.select_tab(tab, window, cx);
                }
            }),
        ];
        let deals = deals_shown(cx).then(|| cx.new(|cx| DealsSection::new(window, cx)));
        let launchers = cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx));
        let mut this = Self {
            tab: StoresTab::Stores,
            cards: store_cards(cx),
            grid_width: Rc::new(Cell::new(px(0.))),
            deals,
            news: None,
            recomps: None,
            launchers,
            _subscriptions: subscriptions,
        };
        if let Some(tab) = sig.update(cx, |p, _| p.take()) {
            this.select_tab(tab, window, cx);
        }
        this
    }

    fn select_tab(&mut self, tab: StoresTab, window: &mut Window, cx: &mut Context<Self>) {
        match tab {
            StoresTab::Stores => self.tab = StoresTab::Stores,
            StoresTab::Deals if self.deals.is_some() => self.tab = StoresTab::Deals,
            StoresTab::News if news_shown(cx) => {
                self.tab = StoresTab::News;
                self.ensure_news(window, cx);
            }
            StoresTab::Recomp if recomps_shown(cx) => {
                self.tab = StoresTab::Recomp;
                self.ensure_recomps(window, cx);
            }
            _ => return,
        }
        cx.notify();
    }

    fn ensure_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if news_shown(cx) && self.news.is_none() {
            self.news = Some(cx.new(|cx| NewsSection::new(window, cx)));
        }
    }

    /// Drops the lazy Recomp section when `iroriRecomps` is turned off.
    fn sync_recomps(&mut self, cx: &mut Context<Self>) {
        if !recomps_shown(cx) {
            let changed = self.recomps.take().is_some() || self.tab == StoresTab::Recomp;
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

    /// Builds or drops the deals as `iroriDeals` changes.
    fn show_deals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (deals_shown(cx), self.deals.is_some()) {
            (true, false) => {
                self.deals = Some(cx.new(|cx| DealsSection::new(window, cx)));
                cx.notify();
            }
            (false, true) => {
                self.deals = None;
                if self.tab == StoresTab::Deals {
                    self.tab = StoresTab::Stores;
                }
                cx.notify();
            }
            _ => {}
        }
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

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let cards = store_cards(cx);
        if cards != self.cards {
            self.cards = cards;
            cx.notify();
        }
    }

    fn tabs(&self, cx: &gpui_kit::App) -> Vec<StoresTab> {
        let mut tabs = Vec::with_capacity(4);
        tabs.push(StoresTab::Stores);
        if self.deals.is_some() {
            tabs.push(StoresTab::Deals);
        }
        if news_shown(cx) {
            tabs.push(StoresTab::News);
        }
        if recomps_shown(cx) {
            tabs.push(StoresTab::Recomp);
        }
        tabs
    }

    fn render_store(&self, data: &StoreCard, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (url, blurb) = website_url_and_blurb(data.runner)?;
        let theme = cx.theme();
        let runner = data.runner;
        let is_steam = runner == Runner::Steam;
        let connected = if is_steam {
            (data.steam_local && data.user.is_some())
                || data.accounts.iter().any(|a| a.signed_in)
                || (data.steam_local
                    && data
                        .steam_client
                        .as_ref()
                        .is_some_and(|c| c.steam_found && c.read_at.is_some()))
        } else {
            data.user.is_some() || data.accounts.iter().any(|a| a.signed_in)
        };
        let can_connect_steam = is_steam && !connected && !data.disabled;
        let can_login = !is_steam && !connected && !data.disabled;

        Some(
            card(cx)
                .id(ElementId::Name(format!("store-{}", runner.id()).into()))
                .debug_selector(move || format!("store-{}", runner.id()))
                .p_5()
                .gap_4()
                .child(
                    h_flex()
                        .gap_2p5()
                        .items_center()
                        .child(
                            store_icon(runner)
                                .size_5()
                                .text_color(theme.muted_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_base()
                                .font_semibold()
                                .truncate()
                                .child(runner.store_name()),
                        )
                        .when(connected, |hdr| {
                            hdr.child(
                                div()
                                    .debug_selector(move || {
                                        format!("store-connected-{}", runner.id())
                                    })
                                    .child(
                                        Tag::success().xsmall().child(t("manage.stores.connected")),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(blurb),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Button::new("open-store")
                                .outline()
                                .icon(IconName::Store)
                                .label(t("manage.stores.open_store"))
                                .on_click(move |_, window, cx| {
                                    if is_steam {
                                        cx.open_url(url);
                                    } else {
                                        open_store_window(runner, None, window, cx);
                                    }
                                }),
                        )
                        .child(
                            Button::new("open-browser")
                                .ghost()
                                .icon(IconName::ExternalLink)
                                .accessibility_label(t("manage.stores.open_browser"))
                                .tooltip(t("manage.stores.open_browser"))
                                .on_click(move |_, _, cx| cx.open_url(url)),
                        )
                        .child(div().flex_1())
                        .when(can_connect_steam, |row| {
                            row.child(
                                Button::new("store-connect-steam")
                                    .debug_selector(|| "store-connect-steam".into())
                                    .label(t("manage.accounts.connect"))
                                    .on_click(|_, window, cx| {
                                        crate::accounts::connect_steam_one_click(window, cx);
                                    }),
                            )
                        })
                        .when(can_login, |row| {
                            row.child(
                                Button::new("login")
                                    .label(t("manage.stores.login"))
                                    .on_click(move |_, window, cx| {
                                        open_login_dialog(runner, window, cx);
                                    }),
                            )
                        }),
                )
                .into_any_element(),
        )
    }
}

impl Render for StoresView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs(cx);
        let (fg, muted, border, primary) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.border,
                theme.primary,
            )
        };
        let body: AnyElement = match self.tab {
            StoresTab::Stores => {
                let mut sorted: Vec<StoreCard> = self
                    .cards
                    .iter()
                    .filter(|c| ACCOUNT_STORES.contains(&c.runner))
                    .cloned()
                    .collect();
                // Show Steam first among storefronts for fast access.
                sorted.sort_by_key(|c| u8::from(c.runner != Runner::Steam));
                let cards: Vec<AnyElement> = sorted
                    .iter()
                    .filter_map(|c| self.render_store(c, cx))
                    .collect();
                v_flex()
                    .gap_8()
                    .child(card_grid_capped(
                        &self.grid_width,
                        MIN_CARD_REM,
                        MAX_STORE_COLUMNS,
                        cards,
                        window,
                    ))
                    .child(self.launchers.clone())
                    .into_any_element()
            }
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
        };
        let description = match self.tab {
            StoresTab::Stores => t("manage.stores.description"),
            StoresTab::Deals => t("manage.stores.description.deals"),
            StoresTab::News => t("manage.stores.description.news"),
            StoresTab::Recomp => t("manage.stores.description.recomp"),
        };

        let tab_bar = h_flex()
            .w_full()
            .flex_shrink_0()
            .gap_10()
            .border_b_1()
            .border_color(border)
            .children(tabs.iter().map(|&tab| {
                let active = self.tab == tab;
                let label = match tab {
                    StoresTab::Stores => t("manage.stores.tab.stores"),
                    StoresTab::Deals => t("manage.stores.tab.deals"),
                    StoresTab::News => t("manage.stores.tab.news"),
                    StoresTab::Recomp => t("manage.stores.tab.recomp"),
                };
                v_flex()
                    .id(ElementId::Name(format!("stores-tab-{}", tab.id()).into()))
                    .debug_selector(move || format!("stores-tab-{}", tab.id()))
                    .cursor_pointer()
                    .gap_2p5()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_tab(tab, window, cx);
                    }))
                    .child(
                        div()
                            .text_2xl()
                            .font_semibold()
                            .text_color(if active { fg } else { muted })
                            .hover(move |s| s.text_color(fg))
                            .child(label),
                    )
                    .child(
                        div()
                            .h(px(3.5))
                            .w_full()
                            .rounded_full()
                            .when(active, |b| b.bg(primary)),
                    )
            }));

        if self.tab == StoresTab::News {
            return v_flex()
                .id("stores-page")
                .size_full()
                .min_h_0()
                .px_6()
                .py_6()
                .gap_5()
                .child(PageHeader::new(t("manage.stores.title")).description(description))
                .child(tab_bar)
                .child(div().flex_1().min_h_0().w_full().child(body))
                .into_any_element();
        }

        v_flex()
            .id("stores-page")
            .size_full()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .px_6()
                    .py_6()
                    .gap_5()
                    .child(PageHeader::new(t("manage.stores.title")).description(description))
                    .child(tab_bar)
                    .child(body),
            )
            .into_any_element()
    }
}
