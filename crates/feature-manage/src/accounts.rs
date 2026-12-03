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
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px, rems,
};
use irori_core::{Runner, StoreAccount};
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use crate::common::{backend_op, card, card_grid_capped, info_tip, plain_tooltip};
use crate::login::{open_account_login_dialog, open_login_dialog};
use crate::stores::website_url_and_blurb;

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
mod model;
#[cfg(test)]
mod tests;
mod xbox_rows;

pub(crate) use model::{
    AccountSection, AccountsHeaderState, StoreCard, classify_card, connect_steam_one_click,
    connected_summary_text, set_store_enabled, store_cards, store_icon,
};
use model::{
    STORE_WIDE, StatusTone, StorefrontStyle, account_name, render_storefront_buttons, status_pill,
    store_icon_tile, store_is_opt_in,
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

    /// Compact horizontal tile for a disconnected store ready to connect.
    fn render_available_card(&self, card_data: &StoreCard, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let runner = card_data.runner;
        let turn_off = Self::turn_off_button(runner);
        let installed_count: usize = if runner == Runner::Steam {
            0
        } else {
            card_data
                .accounts
                .iter()
                .filter(|a| !a.signed_in)
                .map(|a| a.installed)
                .sum()
        };
        let remembered_slot: Option<String> = (runner != Runner::Steam
            && card_data.accounts.len() == 1
            && !card_data.accounts[0].signed_in)
            .then(|| card_data.accounts[0].slot.clone());
        let subtitle: Option<SharedString> = if runner == Runner::Steam {
            Some(t("manage.accounts.steam_available_hint"))
        } else if installed_count == 1 {
            Some(t("manage.accounts.disconnected_installed_one"))
        } else if installed_count > 1 {
            Some(t_args(
                "manage.accounts.disconnected_installed_other",
                &[("count", &installed_count.to_string())],
            ))
        } else {
            website_url_and_blurb(runner).map(|(_, blurb)| blurb)
        };
        let connect_btn: AnyElement = if runner == Runner::Steam {
            Button::new("connect-steam")
                .debug_selector(|| "connect-steam".into())
                .small()
                .outline()
                .icon(IconName::LogIn)
                .label(t("manage.accounts.connect"))
                .on_click(|_, window, cx| connect_steam_one_click(window, cx))
                .into_any_element()
        } else {
            Button::new("login")
                .small()
                .outline()
                .icon(IconName::LogIn)
                .label(t("manage.accounts.connect"))
                .disabled(!self.online)
                .on_click(move |_, window, cx| {
                    if let Some(slot) = remembered_slot.clone() {
                        open_account_login_dialog(runner, Some(slot), window, cx);
                    } else {
                        open_login_dialog(runner, window, cx);
                    }
                })
                .into_any_element()
        };
        let open_store = render_storefront_buttons(runner, StorefrontStyle::IconOnly, cx);
        let top_row = h_flex()
            .w_full()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .items_center()
                    .child(store_icon_tile(runner, true, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().font_semibold().truncate().child(runner.store_name()))
                            .when_some(subtitle, |col, text| {
                                col.child(div().text_xs().text_color(muted).truncate().child(text))
                            }),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .flex_shrink_0()
                    .children(open_store)
                    .child(connect_btn)
                    .children(turn_off),
            );
        let tile = v_flex()
            .id(ElementId::Name(format!("account-{}", runner.id()).into()))
            .debug_selector(move || format!("account-{}", runner.id()))
            .w_full()
            .px_4()
            .py_3p5()
            .gap_2p5()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.group_box)
            .child(top_row);
        #[cfg(target_os = "linux")]
        if runner == Runner::Xbox
            && let Some(live_row) = self.render_xbox_live_row(cx)
        {
            return tile.child(live_row).into_any_element();
        }
        tile.into_any_element()
    }

    fn turn_off_button(runner: Runner) -> Option<AnyElement> {
        store_is_opt_in(runner).then(|| {
            let tip_id = ElementId::Name(format!("turn-off-tip-{}", runner.id()).into());
            let btn_id = format!("turn-off-{}", runner.id());
            div()
                .id(tip_id)
                .tooltip(move |window, cx| {
                    plain_tooltip(t("manage.accounts.turn_off_tooltip"), window, cx)
                })
                .child(
                    Button::new(ElementId::Name(btn_id.clone().into()))
                        .debug_selector(move || btn_id.clone())
                        .small()
                        .ghost()
                        .icon(IconName::PowerOff)
                        .label(t("manage.accounts.turn_off"))
                        .on_click(move |_, _, cx| {
                            backend_op(cx, move |b| {
                                b.settings
                                    .update_app(|s| set_store_enabled(s, runner, false))
                            })
                        }),
                )
                .into_any_element()
        })
    }

    fn render_inactive_card(&self, card_data: &StoreCard, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let runner = card_data.runner;
        let state_label = t("manage.accounts.state.turned_off");
        let description = t_args(
            "manage.accounts.turned_off",
            &[("store", runner.store_name())],
        );
        let action = Button::new("enable")
            .small()
            .outline()
            .label(t("manage.accounts.turn_on"))
            .on_click(move |_, _, cx| {
                backend_op(cx, move |b| {
                    b.settings
                        .update_app(|s| set_store_enabled(s, runner, true))
                })
            });
        let open_store = render_storefront_buttons(runner, StorefrontStyle::GhostLabel, cx);
        card(cx)
            .id(ElementId::Name(format!("account-{}", runner.id()).into()))
            .debug_selector(move || format!("account-{}", runner.id()))
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .child(store_icon_tile(runner, true, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_semibold()
                            .truncate()
                            .child(runner.store_name()),
                    )
                    .child(status_pill(state_label, StatusTone::Muted, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(description),
            )
            .child(
                h_flex()
                    .pt_1()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(action)
                    .children(open_store),
            )
            .into_any_element()
    }

    fn render_card(&self, card_data: &StoreCard, cx: &mut Context<Self>) -> AnyElement {
        if card_data.disabled {
            return self.render_inactive_card(card_data, cx);
        }
        if classify_card(card_data) == AccountSection::Available {
            return self.render_available_card(card_data, cx);
        }
        if card_data.local {
            return self.render_local_card(card_data, cx);
        }

        let (muted, radius, background, border, warning) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.radius,
                theme.background,
                theme.border,
                theme.warning,
            )
        };
        let runner = card_data.runner;
        #[cfg(target_os = "linux")]
        let xbox_live_expired = runner == Runner::Xbox && self.xbox_live.expired.is_some();
        #[cfg(not(target_os = "linux"))]
        let xbox_live_expired = false;
        let any_expired =
            card_data.accounts.iter().any(|a| a.expired.is_some()) || xbox_live_expired;
        let signed_in =
            card_data.accounts.iter().any(|a| a.signed_in) || card_data.xbox_live_connected;
        let state_pill = if card_data.expired.is_some() || any_expired {
            status_pill(t("manage.accounts.state.expired"), StatusTone::Warning, cx)
        } else if signed_in {
            status_pill(
                t("manage.accounts.state.signed_in"),
                StatusTone::Connected,
                cx,
            )
        } else {
            status_pill(
                t("manage.accounts.state.disconnected"),
                StatusTone::Muted,
                cx,
            )
        };
        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        let disconnect_id = format!("disconnect-{}", runner.id());
        let disconnect_btn = Button::new(ElementId::Name(disconnect_id.clone().into()))
            .debug_selector(move || disconnect_id.clone())
            .xsmall()
            .ghost()
            .icon(IconName::Unlink)
            .label(t("manage.accounts.disconnect"))
            .loading(disconnecting)
            .disabled(disconnecting)
            .on_click(
                cx.listener(move |this, _, window, cx| this.confirm_disconnect(runner, window, cx)),
            );

        let multi_summary = (card_data.accounts.len() > 1).then(|| {
            let accounts_label = t_args(
                "manage.accounts.accounts_count_other",
                &[("count", &card_data.accounts.len().to_string())],
            );
            let total_games: usize = card_data.accounts.iter().map(|a| a.games).sum();
            let games_label = match total_games {
                1 => t("manage.accounts.games_one"),
                n => t_args("manage.accounts.games_other", &[("count", &n.to_string())]),
            };
            div()
                .text_xs()
                .text_color(muted)
                .child(t_args(
                    "manage.accounts.accounts_summary",
                    &[("accounts", &accounts_label), ("games", &games_label)],
                ))
                .into_any_element()
        });

        let detail: AnyElement = if !card_data.accounts.is_empty() {
            let several = card_data.accounts.len() > 1;
            v_flex()
                .gap_2()
                .children(
                    card_data
                        .accounts
                        .iter()
                        .map(|account| self.render_account(runner, account, several, cx)),
                )
                .children(multi_summary)
                .into_any_element()
        } else if let Some(reason) = &card_data.expired {
            v_flex()
                .gap_1()
                .p_3()
                .rounded(radius)
                .bg(background)
                .border_1()
                .border_color(warning)
                .child(
                    h_flex()
                        .gap_2()
                        .items_start()
                        .child(
                            div().pt_0p5().child(
                                Icon::new(IconName::TriangleAlert)
                                    .small()
                                    .text_color(warning),
                            ),
                        )
                        .child(div().flex_1().min_w_0().text_sm().child(t_args(
                            "manage.accounts.expired_hint",
                            &[("store", runner.store_name())],
                        ))),
                )
                .when(!reason.is_empty(), |col| {
                    col.child(div().text_xs().text_color(muted).child(reason.clone()))
                })
                .into_any_element()
        } else if runner == Runner::Xbox && cfg!(target_os = "linux") {
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_2p5()
                .rounded(radius)
                .bg(background)
                .border_1()
                .border_color(border)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .child(t("manage.accounts.xbox_store_title")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("manage.stores.blurb.xbox")),
                        ),
                )
                .child(
                    Button::new("xbox-store-connect")
                        .small()
                        .outline()
                        .icon(IconName::LogIn)
                        .label(t("manage.accounts.connect"))
                        .disabled(!self.online)
                        .on_click(move |_, window, cx| open_login_dialog(runner, window, cx)),
                )
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let detail = if runner == Runner::Xbox && cfg!(target_os = "linux") {
            #[cfg(target_os = "linux")]
            let live_row = self.render_xbox_live_row(cx);
            #[cfg(not(target_os = "linux"))]
            let live_row: Option<AnyElement> = None;
            v_flex()
                .gap_2()
                .child(detail)
                .children(live_row)
                .child(self.render_xbox_market_row(cx))
                .into_any_element()
        } else {
            detail
        };

        let storefront = render_storefront_buttons(runner, StorefrontStyle::Full, cx);
        let turn_off = Self::turn_off_button(runner);
        let right_actions = if signed_in {
            h_flex()
                .gap_1()
                .items_center()
                .flex_wrap()
                .when(card_data.can_add, |row| {
                    row.child(
                        Button::new("add-account")
                            .debug_selector(|| "add-account".into())
                            .small()
                            .ghost()
                            .icon(IconName::Plus)
                            .label(t("manage.accounts.add_account"))
                            .disabled(!self.online)
                            .on_click(move |_, window, cx| {
                                open_account_login_dialog(runner, None, window, cx)
                            }),
                    )
                })
                .children(turn_off)
        } else {
            h_flex()
                .gap_1()
                .items_center()
                .flex_wrap()
                .child(
                    Button::new("login")
                        .small()
                        .primary()
                        .icon(IconName::LogIn)
                        .label(t("manage.accounts.login_again"))
                        .disabled(!self.online)
                        .on_click(move |_, window, cx| open_login_dialog(runner, window, cx)),
                )
                .children(turn_off)
        };
        let footer = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_2p5()
            .border_t_1()
            .border_color(border)
            .children(storefront)
            .child(right_actions);

        card(cx)
            .id(ElementId::Name(format!("account-{}", runner.id()).into()))
            .debug_selector(move || format!("account-{}", runner.id()))
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .child(store_icon_tile(runner, false, cx))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(div().font_semibold().truncate().child(runner.store_name()))
                            .child(state_pill),
                    )
                    .child(disconnect_btn),
            )
            .child(div().flex_1().child(detail))
            .child(footer)
            .into_any_element()
    }

    /// One account of a store: its name, what it holds and its actions.
    fn render_account(
        &self,
        runner: Runner,
        account: &StoreAccount,
        several: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let key = (runner, account.slot.clone());
        let refreshing = self.refreshing.contains(&key) || self.syncing_all;
        let logging_out = self.logging_out.contains(&key);
        let name = account_name(account);
        let (detail, warn) = if account.expired.is_some() {
            (t("manage.accounts.account_expired"), true)
        } else if account.signed_in {
            let games = match account.games {
                1 => t("manage.accounts.games_one"),
                n => t_args("manage.accounts.games_other", &[("count", &n.to_string())]),
            };
            (games, false)
        } else {
            let installed = match account.installed {
                1 => t("manage.accounts.signed_out_installed_one"),
                n => t_args(
                    "manage.accounts.signed_out_installed_other",
                    &[("count", &n.to_string())],
                ),
            };
            (installed, false)
        };
        let login = |id: &'static str, label: SharedString, primary: bool| {
            let slot = account.slot.clone();
            Button::new(id)
                .small()
                .when(primary, |b| b.primary())
                .when(!primary, |b| b.outline())
                .icon(IconName::LogIn)
                .label(label)
                .disabled(!self.online)
                .on_click(move |_, window, cx| {
                    open_account_login_dialog(runner, Some(slot.clone()), window, cx)
                })
        };
        let account_overflow = {
            let view = cx.entity().downgrade();
            let account = account.clone();
            let menu_id =
                ElementId::Name(format!("acc-more-{}-{}", runner.id(), account.slot).into());
            Button::new(menu_id)
                .xsmall()
                .ghost()
                .icon(IconName::Ellipsis)
                .tooltip(t("manage.accounts.account_actions"))
                .loading(logging_out)
                .disabled(logging_out)
                .dropdown_menu(move |menu, _, _| {
                    let view = view.clone();
                    let account = account.clone();
                    menu.item(
                        PopupMenuItem::new(t("manage.accounts.logout"))
                            .icon(IconName::LogOut)
                            .disabled(logging_out)
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.confirm_logout(
                                        runner,
                                        account.clone(),
                                        several,
                                        window,
                                        cx,
                                    )
                                });
                            }),
                    )
                })
        };
        let actions = if account.expired.is_some() {
            h_flex()
                .gap_1()
                .items_center()
                .child(login("login-again", t("manage.accounts.login_again"), true))
                .child(account_overflow)
        } else if account.signed_in {
            let slot = account.slot.clone();
            h_flex()
                .gap_1()
                .items_center()
                .when(
                    runner == Runner::Xbox
                        && account.slot == irori_core::store::MAIN_ACCOUNT
                        && crate::xbox::xbox_offline_available(cx),
                    |row| {
                        row.child(
                            Button::new("xbox-offline-play")
                                .small()
                                .ghost()
                                .icon(IconName::HardDrive)
                                .label(t("manage.xbox.offline.button"))
                                .on_click(|_, window, cx| {
                                    crate::xbox::open_offline_play_dialog(window, cx)
                                }),
                        )
                    },
                )
                .child(
                    Button::new("refresh")
                        .small()
                        .ghost()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.accounts.sync"))
                        .tooltip(t("manage.accounts.refresh"))
                        .loading(refreshing)
                        .disabled(!self.online || refreshing)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.refresh(runner, slot.clone(), window, cx)
                        })),
                )
                .child(account_overflow)
        } else {
            h_flex()
                .gap_1()
                .items_center()
                .child(login("login", t("manage.accounts.login"), false))
        };
        let avatar_bg = if warn {
            theme.warning.opacity(0.14)
        } else {
            theme.muted.opacity(0.55)
        };
        let avatar_border = if warn {
            theme.warning.opacity(0.32)
        } else {
            theme.border
        };
        let id = format!("account-{}-{}", runner.id(), account.slot);
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .gap_2p5()
            .px_3()
            .py_2p5()
            .rounded(theme.radius)
            .bg(theme.background)
            .border_1()
            .border_color(if warn { theme.warning } else { theme.border })
            .items_center()
            .child(
                div()
                    .w_8()
                    .h_8()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(avatar_bg)
                    .border_1()
                    .border_color(avatar_border)
                    .flex_shrink_0()
                    .child(Icon::new(IconName::CircleUser).small().text_color(if warn {
                        theme.warning
                    } else {
                        theme.muted_foreground
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().font_medium().truncate().child(name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if warn {
                                theme.warning
                            } else {
                                theme.muted_foreground
                            })
                            .child(detail),
                    ),
            )
            .child(actions.flex_shrink_0())
            .into_any_element()
    }

    /// A store detected locally (Steam): unified source rows for local
    /// installs, Steam client library reads, and optional Steam account login.
    fn render_local_card(&self, card_data: &StoreCard, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let runner = card_data.runner;
        let found = card_data.user.is_some();
        let refreshing =
            self.refreshing.contains(&(runner, STORE_WIDE.to_string())) || self.syncing_all;
        let muted = theme.muted_foreground;
        let border = theme.border;
        let radius = theme.radius;
        let background = theme.background;
        let info_color = theme.info;
        let info_bg = theme.info.opacity(0.12);
        let info_border = theme.info.opacity(0.24);
        let muted_tile_bg = theme.muted.opacity(0.45);
        let account_expired =
            card_data.expired.is_some() || card_data.accounts.iter().any(|a| a.expired.is_some());
        let account_signed_in = card_data.accounts.iter().any(|a| a.signed_in);

        let state_pill = if account_expired {
            status_pill(t("manage.accounts.state.expired"), StatusTone::Warning, cx)
        } else if account_signed_in {
            status_pill(
                t("manage.accounts.state.signed_in"),
                StatusTone::Connected,
                cx,
            )
        } else if found {
            status_pill(t("manage.accounts.state.local"), StatusTone::Local, cx)
        } else {
            status_pill(t("manage.accounts.state.not_found"), StatusTone::Muted, cx)
        };

        let hidden_chip = card_data.steam_hidden.clone().map(|full_text| {
            let chip_label = card_data
                .steam_hidden_chip
                .clone()
                .unwrap_or_else(|| t("manage.steam_hidden.chip_unknown"));
            div()
                .id(ElementId::Name("steam-hidden-note".into()))
                .debug_selector(|| "steam-hidden-note".into())
                .tooltip(move |window, cx| plain_tooltip(full_text.clone(), window, cx))
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .px_2()
                        .py_1()
                        .rounded(radius)
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(IconName::Info).xsmall())
                        .child(chip_label),
                )
        });

        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        let disconnect_btn = Button::new("disconnect-steam")
            .debug_selector(|| "disconnect-steam".into())
            .xsmall()
            .ghost()
            .icon(IconName::Unlink)
            .label(t("manage.accounts.disconnect"))
            .loading(disconnecting)
            .disabled(disconnecting)
            .on_click(
                cx.listener(move |this, _, window, cx| this.confirm_disconnect(runner, window, cx)),
            );

        let local_count_label = found.then(|| match card_data.games {
            1 => t("manage.accounts.installed_one"),
            n => t_args(
                "manage.accounts.installed_other",
                &[("count", &n.to_string())],
            ),
        });
        let local_subtitle = if found {
            t_args(
                "manage.accounts.local_hint",
                &[("store", runner.store_name())],
            )
        } else {
            t_args(
                "manage.accounts.local_missing",
                &[("store", runner.store_name())],
            )
        };

        let local_source_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3p5()
            .py_3()
            .rounded(radius)
            .bg(background)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w_8()
                            .h_8()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius)
                            .bg(if found { info_bg } else { muted_tile_bg })
                            .border_1()
                            .border_color(if found { info_border } else { border })
                            .flex_shrink_0()
                            .child(Icon::new(IconName::HardDrive).small().text_color(if found {
                                info_color
                            } else {
                                muted
                            })),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(t("manage.accounts.local_source_title")),
                                    )
                                    .when_some(local_count_label, |row, count| {
                                        row.child(
                                            div()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(info_color)
                                                .child(count),
                                        )
                                    }),
                            )
                            .child(div().text_xs().text_color(muted).child(local_subtitle)),
                    ),
            )
            .child(
                div()
                    .id(ElementId::Name(
                        format!("rescan-tip-{}", runner.id()).into(),
                    ))
                    .flex_shrink_0()
                    .tooltip(move |window, cx| {
                        plain_tooltip(t("manage.accounts.rescan_tooltip"), window, cx)
                    })
                    .child(
                        Button::new("rescan")
                            .small()
                            .outline()
                            .icon(IconName::RefreshCw)
                            .label(t("manage.accounts.rescan"))
                            .loading(refreshing)
                            .disabled(refreshing)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.refresh(runner, STORE_WIDE.to_string(), window, cx)
                            })),
                    ),
            );

        let reading = self.steam_ops.read(cx).reading;
        let client_row = runner.has_optional_account().then(|| {
            card_data
                .steam_client
                .as_ref()
                .filter(|s| s.steam_found)
                .map(|s| crate::steam_library::render_section(s, reading, cx))
        });
        let optional_row = runner
            .has_optional_account()
            .then(|| self.render_optional_account(card_data, cx));

        let open_store = render_storefront_buttons(runner, StorefrontStyle::Full, cx);
        let steam_connected = found
            || account_signed_in
            || card_data
                .steam_client
                .as_ref()
                .is_some_and(|c| c.steam_found && c.read_at.is_some());

        card(cx)
            .id(ElementId::Name(format!("account-{}", runner.id()).into()))
            .debug_selector(move || format!("account-{}", runner.id()))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2p5()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2p5()
                            .items_center()
                            .child(store_icon_tile(runner, !found && !account_signed_in, cx))
                            .child(div().font_semibold().child(runner.store_name()))
                            .child(
                                div()
                                    .when(steam_connected, |d| {
                                        d.debug_selector(|| "store-connected-steam".into())
                                    })
                                    .child(state_pill),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1p5()
                            .items_center()
                            .children(hidden_chip)
                            .children(open_store)
                            .child(disconnect_btn),
                    ),
            )
            .children(card_data.steam_waiting.clone().map(|text| {
                h_flex()
                    .debug_selector(|| "steam-shortcuts-waiting".into())
                    .gap_2()
                    .min_w_0()
                    .text_xs()
                    .text_color(muted)
                    .child(Icon::new(IconName::Clock).xsmall())
                    .child(div().min_w_0().child(text))
            }))
            .child(
                v_flex()
                    .gap_2()
                    .child(local_source_row)
                    .children(client_row.flatten())
                    .children(optional_row),
            )
            .into_any_element()
    }

    /// The account part of a store that works without one (Steam): who is
    /// logged in and how many games the account adds, or why to log in.
    fn render_optional_account(&self, card_data: &StoreCard, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let runner = card_data.runner;
        let store = runner.store_name();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let radius = theme.radius;
        let background = theme.background;
        let warning = theme.warning;
        let success = theme.success;
        let account = card_data.accounts.iter().find(|a| a.signed_in).cloned();
        let logging_out = account
            .as_ref()
            .is_some_and(|a| self.logging_out.contains(&(runner, a.slot.clone())));

        match (&card_data.expired, account) {
            (Some(reason), account) => {
                let logout_menu = account.map(|acc| {
                    let view = cx.entity().downgrade();
                    Button::new("optional-more")
                        .xsmall()
                        .ghost()
                        .icon(IconName::Ellipsis)
                        .tooltip(t("manage.accounts.account_actions"))
                        .loading(logging_out)
                        .disabled(logging_out)
                        .dropdown_menu(move |menu, _, _| {
                            let view = view.clone();
                            let acc = acc.clone();
                            menu.item(
                                PopupMenuItem::new(t("manage.accounts.logout"))
                                    .icon(IconName::LogOut)
                                    .disabled(logging_out)
                                    .on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.confirm_logout(
                                                runner,
                                                acc.clone(),
                                                false,
                                                window,
                                                cx,
                                            )
                                        });
                                    }),
                            )
                        })
                });
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3p5()
                    .py_3()
                    .rounded(radius)
                    .bg(background)
                    .border_1()
                    .border_color(warning)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(16.))
                            .items_start()
                            .gap_3()
                            .child(
                                div()
                                    .w_8()
                                    .h_8()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(radius)
                                    .bg(warning.opacity(0.14))
                                    .border_1()
                                    .border_color(warning.opacity(0.32))
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(IconName::TriangleAlert)
                                            .small()
                                            .text_color(warning),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .child(
                                                div().text_sm().font_medium().child(t(
                                                    "manage.accounts.steam_account_title",
                                                )),
                                            )
                                            .child(info_tip(
                                                "steam-account",
                                                t("manage.accounts.steam_account_tip"),
                                                cx,
                                            )),
                                    )
                                    .child(div().text_xs().child(t_args(
                                        "manage.accounts.expired_hint",
                                        &[("store", store)],
                                    )))
                                    .when(!reason.is_empty(), |col| {
                                        col.child(
                                            div().text_xs().text_color(muted).child(reason.clone()),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                Button::new("optional-login")
                                    .small()
                                    .primary()
                                    .icon(IconName::LogIn)
                                    .label(t("manage.accounts.login_again"))
                                    .disabled(!self.online)
                                    .on_click(move |_, window, cx| {
                                        open_login_dialog(runner, window, cx)
                                    }),
                            )
                            .children(logout_menu),
                    )
                    .into_any_element()
            }
            (None, Some(account)) => {
                let name = account_name(&account);
                let games = match account.games {
                    1 => t("manage.accounts.optional_games_one"),
                    n => t_args(
                        "manage.accounts.optional_games_other",
                        &[("count", &n.to_string())],
                    ),
                };
                let view = cx.entity().downgrade();
                let logout_acc = account.clone();
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3p5()
                    .py_3()
                    .rounded(radius)
                    .bg(background)
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(16.))
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w_8()
                                    .h_8()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .bg(success.opacity(0.12))
                                    .border_1()
                                    .border_color(success.opacity(0.24))
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(IconName::CircleUser).small().text_color(success),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .flex_wrap()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_medium()
                                                    .truncate()
                                                    .child(name),
                                            )
                                            .child(
                                                div().text_xs().text_color(success).child(t(
                                                    "manage.accounts.steam_account_title",
                                                )),
                                            ),
                                    )
                                    .child(div().text_xs().text_color(muted).child(games)),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .flex_shrink_0()
                            .when(
                                runner == Runner::Steam
                                    && crate::friends::steam_friends_available(cx),
                                |row| {
                                    row.child(
                                        Button::new("optional-friends")
                                            .small()
                                            .ghost()
                                            .icon(IconName::Users)
                                            .label(t("manage.friends.button"))
                                            .on_click(|_, window, cx| {
                                                crate::friends::open_steam_friends_dialog(
                                                    window, cx,
                                                )
                                            }),
                                    )
                                },
                            )
                            .child(
                                Button::new("optional-more")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Ellipsis)
                                    .tooltip(t("manage.accounts.account_actions"))
                                    .loading(logging_out)
                                    .disabled(logging_out)
                                    .dropdown_menu(move |menu, _, _| {
                                        let view = view.clone();
                                        let acc = logout_acc.clone();
                                        menu.item(
                                            PopupMenuItem::new(t("manage.accounts.logout"))
                                                .icon(IconName::LogOut)
                                                .disabled(logging_out)
                                                .on_click(move |_, window, cx| {
                                                    let _ = view.update(cx, |this, cx| {
                                                        this.confirm_logout(
                                                            runner,
                                                            acc.clone(),
                                                            false,
                                                            window,
                                                            cx,
                                                        )
                                                    });
                                                }),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
            }
            (None, None) => h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3p5()
                .py_3()
                .rounded(radius)
                .bg(background.opacity(0.6))
                .border_1()
                .border_color(border)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(rems(16.))
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .w_8()
                                .h_8()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(radius)
                                .bg(theme.muted.opacity(0.45))
                                .border_1()
                                .border_color(border)
                                .flex_shrink_0()
                                .child(Icon::new(IconName::Cloud).small().text_color(muted)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .child(t("manage.accounts.steam_account_title")),
                                        )
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(radius / 2.)
                                                .bg(theme.muted.opacity(0.6))
                                                .border_1()
                                                .border_color(border)
                                                .text_xs()
                                                .text_color(muted)
                                                .child(t("manage.accounts.optional_badge")),
                                        )
                                        .child(info_tip(
                                            "steam-account",
                                            t("manage.accounts.steam_account_tip"),
                                            cx,
                                        )),
                                )
                                .child(div().text_xs().text_color(muted).child(t_args(
                                    "manage.accounts.optional_login_hint",
                                    &[("store", store)],
                                ))),
                        ),
                )
                .child(
                    Button::new("optional-login")
                        .small()
                        .outline()
                        .icon(IconName::LogIn)
                        .label(t("manage.accounts.login"))
                        .disabled(!self.online)
                        .on_click(move |_, window, cx| open_login_dialog(runner, window, cx)),
                )
                .into_any_element(),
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
