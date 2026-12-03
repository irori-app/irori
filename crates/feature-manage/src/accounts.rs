//! Store accounts and unified store cards (embedded inside
//! [`StoresView`](crate::StoresView) at [`Route::Stores`](irori_ui::Route::Stores)):
//! every account of each store with its game count, storefront access,
//! sync / log out / add-account actions, Steam's unified local/client/account
//! sources, Linux Xbox unified Microsoft Store + Xbox Live sources, and compact
//! tiles for stores not yet connected.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Styled as _, Subscription, Window, div, px, rems,
};
use irori_core::Runner;
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use crate::common::card_grid_capped;

/// Stores with a card on the accounts page, in display order. Steam is
/// detected on this computer and also supports an optional account sign-in.
pub(crate) const ACCOUNT_STORES: [Runner; 7] = [
    Runner::Legendary,
    Runner::Gog,
    Runner::Nile,
    Runner::Zoom,
    Runner::Itch,
    Runner::Xbox,
    Runner::Steam,
];

/// Narrowest a connected account card gets before dropping a column, in rem.
const CONNECTED_CARD_REM: f32 = 22.;
/// Narrowest an available or inactive store tile gets before dropping a column, in rem.
const COMPACT_CARD_REM: f32 = 18.;
/// Comfortable maximum width of the Accounts page content, in rem.
const PAGE_MAX_WIDTH_REM: f32 = 74.;

mod actions;
mod cards;
mod local_cards;
mod model;
#[cfg(test)]
mod tests;
mod xbox_rows;

pub(crate) use model::{
    AccountSection, AccountsHeaderState, StoreCard, classify_card, connect_steam_one_click,
    connected_summary_text, set_store_enabled, store_cards, store_icon,
};

/// One card per store with its account state and actions.
pub struct AccountsView {
    embedded: bool,
    launchers: Option<Entity<crate::launchers::LaunchersSection>>,
    cards: Vec<StoreCard>,
    /// Measured widths of each grid at the last layout.
    connected_grid_width: Rc<Cell<Pixels>>,
    available_grid_width: Rc<Cell<Pixels>>,
    inactive_grid_width: Rc<Cell<Pixels>>,
    online: bool,
    syncing_all: bool,
    disconnecting_all: bool,
    /// Accounts being refreshed or logged out, by store and slot.
    refreshing: BTreeSet<(Runner, String)>,
    logging_out: BTreeSet<(Runner, String)>,
    disconnecting: BTreeSet<Runner>,
    steam_ops: gpui_kit::Entity<crate::steam_library::SteamLibraryOps>,
    xbox_market: Entity<InputState>,
    #[cfg(target_os = "linux")]
    xbox_live: irori_launchers::XboxAccountStatus,
    #[cfg(target_os = "linux")]
    xbox_live_signing_out: bool,
    _subscriptions: Vec<Subscription>,
}

impl AccountsView {
    #[cfg(test)]
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(false, None, window, cx)
    }

    pub(crate) fn new_embedded(
        launchers: Entity<crate::launchers::LaunchersSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(true, Some(launchers), window, cx)
    }

    fn build(
        embedded: bool,
        launchers: Option<Entity<crate::launchers::LaunchersSection>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let m = models(cx).clone();
        let steam_ops = crate::steam_library::steam_library_ops(cx);
        let initial_market = m.settings.read(cx).app.xbox_market.clone();
        let xbox_market = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.accounts.xbox_market_placeholder"))
                .default_value(initial_market)
        });
        let subscriptions = vec![
            cx.observe(&m.accounts, |this, _, cx| this.rebuild(cx)),
            cx.observe(&m.library, |this, _, cx| this.rebuild(cx)),
            cx.observe_in(&m.settings, window, |this, _, window, cx| {
                this.sync_xbox_market(window, cx);
                this.rebuild(cx);
            }),
            cx.observe(&steam_ops, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &xbox_market,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.commit_xbox_market(window, cx);
                    }
                },
            ),
        ];
        let mut this = Self {
            embedded,
            launchers,
            cards: Vec::new(),
            connected_grid_width: Rc::new(Cell::new(px(0.))),
            available_grid_width: Rc::new(Cell::new(px(0.))),
            inactive_grid_width: Rc::new(Cell::new(px(0.))),
            online: true,
            syncing_all: false,
            disconnecting_all: false,
            refreshing: BTreeSet::new(),
            logging_out: BTreeSet::new(),
            disconnecting: BTreeSet::new(),
            steam_ops,
            xbox_market,
            #[cfg(target_os = "linux")]
            xbox_live: irori_launchers::XboxAccountStatus::default(),
            #[cfg(target_os = "linux")]
            xbox_live_signing_out: false,
            _subscriptions: subscriptions,
        };
        this.rebuild(cx);
        this
    }

    pub(crate) fn header_state(&self) -> AccountsHeaderState {
        let connected_runners = self
            .cards
            .iter()
            .filter(|c| classify_card(c) == AccountSection::Connected)
            .map(|c| c.runner)
            .collect();
        AccountsHeaderState {
            summary: connected_summary_text(&self.cards),
            connected_runners,
            online: self.online,
            syncing_all: self.syncing_all,
            disconnecting_all: self.disconnecting_all,
        }
    }
}

impl Render for AccountsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.cards.clone();
        #[cfg(target_os = "linux")]
        let xbox_live_expired = self.xbox_live.expired.is_some();
        #[cfg(not(target_os = "linux"))]
        let xbox_live_expired = false;
        let expired_stores: Vec<&str> = snapshot
            .iter()
            .filter(|c| {
                !c.disabled
                    && (c.expired.is_some()
                        || c.accounts.iter().any(|a| a.expired.is_some())
                        || (c.runner == Runner::Xbox && xbox_live_expired))
            })
            .map(|c| c.runner.store_name())
            .collect();

        let mut connected_cards = Vec::new();
        let mut connected_steam: Option<AnyElement> = None;
        let mut connected_runners: Vec<Runner> = Vec::new();
        let mut available_cards = Vec::new();
        let mut inactive_cards = Vec::new();

        for card_data in &snapshot {
            let rendered = self.render_card(card_data, cx);
            match classify_card(card_data) {
                AccountSection::Connected => {
                    connected_runners.push(card_data.runner);
                    if card_data.runner == Runner::Steam {
                        connected_steam = Some(rendered);
                    } else {
                        connected_cards.push(rendered);
                    }
                }
                AccountSection::Available => available_cards.push(rendered),
                AccountSection::Inactive => inactive_cards.push(rendered),
            }
        }

        let has_connected = !connected_cards.is_empty() || connected_steam.is_some();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let connected_max_cols = if self.embedded { 3 } else { 2 };
        let compact_max_cols = if self.embedded { 4 } else { 2 };

        let sections = v_flex()
            .w_full()
            .gap_8()
            .when(!self.online, |this| {
                this.child(Alert::warning(
                    "accounts-offline",
                    t("manage.accounts.offline"),
                ))
            })
            .when(!expired_stores.is_empty(), |this| {
                this.child(Alert::warning(
                    "accounts-expired-banner",
                    t_args(
                        "manage.accounts.expired_banner",
                        &[("stores", &expired_stores.join(", "))],
                    ),
                ))
            })
            .when(has_connected, |this| {
                this.child(
                    v_flex()
                        .gap_3()
                        .child(SectionTitle::new(t("manage.accounts.section.connected")))
                        .when(!connected_cards.is_empty(), |sec| {
                            sec.child(card_grid_capped(
                                &self.connected_grid_width,
                                CONNECTED_CARD_REM,
                                connected_max_cols,
                                connected_cards,
                                window,
                            ))
                        })
                        .children(connected_steam),
                )
            })
            .when(!available_cards.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap_3()
                        .child(
                            SectionTitle::new(t("manage.accounts.section.available")).trailing(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.accounts.available_hint")),
                            ),
                        )
                        .child(card_grid_capped(
                            &self.available_grid_width,
                            COMPACT_CARD_REM,
                            compact_max_cols,
                            available_cards,
                            window,
                        )),
                )
            })
            .children(self.launchers.clone())
            .when(!inactive_cards.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap_3()
                        .child(SectionTitle::new(t("manage.accounts.section.inactive")))
                        .child(card_grid_capped(
                            &self.inactive_grid_width,
                            COMPACT_CARD_REM,
                            compact_max_cols,
                            inactive_cards,
                            window,
                        )),
                )
            });

        if self.embedded {
            return div()
                .id("accounts-embedded")
                .w_full()
                .child(sections)
                .into_any_element();
        }

        let summary_text = connected_summary_text(&snapshot);
        let summary_bg = theme.muted.opacity(0.6);
        let border = theme.border;
        let mut actions: Vec<AnyElement> = Vec::new();
        if let Some(summary) = summary_text {
            actions.push(
                div()
                    .debug_selector(|| "accounts-summary".into())
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .bg(summary_bg)
                    .border_1()
                    .border_color(border)
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(summary)
                    .into_any_element(),
            );
        }
        if has_connected {
            let runners_to_disconnect = connected_runners.clone();
            actions.push(
                Button::new("accounts-sync-all")
                    .debug_selector(|| "accounts-sync-all".into())
                    .small()
                    .outline()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.accounts.sync_all"))
                    .loading(self.syncing_all)
                    .disabled(!self.online || self.syncing_all)
                    .on_click(cx.listener(|this, _, window, cx| this.refresh_all(window, cx)))
                    .into_any_element(),
            );
            actions.push(
                Button::new("accounts-disconnect-all")
                    .debug_selector(|| "accounts-disconnect-all".into())
                    .small()
                    .ghost()
                    .icon(IconName::Unlink)
                    .label(t("manage.accounts.disconnect_all"))
                    .loading(self.disconnecting_all)
                    .disabled(self.disconnecting_all)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.confirm_disconnect_all(runners_to_disconnect.clone(), window, cx)
                    }))
                    .into_any_element(),
            );
        }
        let header = (!actions.is_empty()).then(|| {
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap_2()
                .children(actions)
        });

        v_flex()
            .id("accounts-page")
            .size_full()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(PAGE_MAX_WIDTH_REM))
                    .px_6()
                    .pt_3()
                    .pb_6()
                    .gap_4()
                    .children(header)
                    .child(sections),
            )
            .into_any_element()
    }
}
