//! Local-detection and optional-account store card rendering (Steam, Xbox).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::Runner;
use irori_ui::i18n::{t, t_args};

use crate::common::{card, info_tip, plain_tooltip};
use crate::login::open_login_dialog;

use super::AccountsView;
use super::model::*;

impl AccountsView {
    /// A store detected locally (Steam): unified source rows for local
    /// installs, Steam client library reads, and optional Steam account login.
    pub(super) fn render_local_card(
        &self,
        card_data: &StoreCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let runner = card_data.runner;
        let found = card_data.user.is_some();
        let refreshing =
            self.refreshing.contains(&(runner, STORE_WIDE.to_string())) || self.syncing_all;
        let muted = theme.muted_foreground;
        let border = irori_ui::surface::hairline_color(cx);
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
    pub(super) fn render_optional_account(
        &self,
        card_data: &StoreCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let runner = card_data.runner;
        let store = runner.store_name();
        let muted = theme.muted_foreground;
        let border = irori_ui::surface::hairline_color(cx);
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
