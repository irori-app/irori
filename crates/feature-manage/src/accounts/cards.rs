//! Available, inactive, and connected store account card rendering.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div,
};
use irori_core::{Runner, StoreAccount};
use irori_ui::i18n::{t, t_args};

use crate::common::{backend_op, card, plain_tooltip};
use crate::login::{open_account_login_dialog, open_login_dialog};
use crate::stores::website_url_and_blurb;

use super::AccountsView;
use super::model::*;

impl AccountsView {
    /// Compact horizontal tile for a disconnected store ready to connect.
    pub(super) fn render_available_card(
        &self,
        card_data: &StoreCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let sheen = if theme.mode.is_dark() {
            gpui_kit::white().opacity(0.06)
        } else {
            gpui_kit::white().opacity(0.45)
        };
        let tile = v_flex()
            .id(ElementId::Name(format!("account-{}", runner.id()).into()))
            .debug_selector(move || format!("account-{}", runner.id()))
            .relative()
            .overflow_hidden()
            .w_full()
            .px_4()
            .py_3p5()
            .gap_2p5()
            .rounded(gpui_kit::rems(0.85))
            .border_1()
            .border_color(irori_ui::surface::hairline_color(cx))
            .bg(theme.group_box)
            .shadow(irori_ui::surface::elevation_shadow(cx))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(gpui_kit::px(1.))
                    .bg(sheen),
            )
            .child(top_row);
        #[cfg(target_os = "linux")]
        if runner == Runner::Xbox
            && let Some(live_row) = self.render_xbox_live_row(cx)
        {
            return tile.child(live_row).into_any_element();
        }
        tile.into_any_element()
    }

    pub(super) fn turn_off_button(runner: Runner) -> Option<AnyElement> {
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

    pub(super) fn render_inactive_card(
        &self,
        card_data: &StoreCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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

    pub(super) fn render_card(&self, card_data: &StoreCard, cx: &mut Context<Self>) -> AnyElement {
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
    pub(super) fn render_account(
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
            .border_color(if warn {
                theme.warning
            } else {
                irori_ui::surface::hairline_color(cx)
            })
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
}
