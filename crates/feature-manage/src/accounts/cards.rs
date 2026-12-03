//! Account row and opt-in store toggle rendering for the Stores Hub.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div,
};
use irori_core::{Runner, StoreAccount};
use irori_ui::i18n::{t, t_args};

use crate::common::{PILL, backend_op, plain_tooltip};
use crate::login::open_account_login_dialog;

use super::AccountsView;
use super::model::*;

impl AccountsView {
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
                        .rounded(PILL)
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

    /// One account of a store: its name, what it holds, default badge, optional
    /// Steam auto-switch readiness pill, and actions.
    pub(super) fn render_account(
        &self,
        runner: Runner,
        account: &StoreAccount,
        several: bool,
        is_default: bool,
        steam_auto_switch_ready: Option<bool>,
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
                .rounded(PILL)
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
            let show_set_default = several && account.signed_in && !is_default;
            Button::new(menu_id)
                .xsmall()
                .ghost()
                .rounded(PILL)
                .icon(IconName::Ellipsis)
                .tooltip(t("manage.accounts.account_actions"))
                .loading(logging_out)
                .disabled(logging_out)
                .dropdown_menu(move |menu, _, _| {
                    let view_default = view.clone();
                    let account_id = account.account_id.clone();
                    let menu = if show_set_default {
                        menu.item(
                            PopupMenuItem::new(t("manage.accounts.set_default"))
                                .icon(IconName::Star)
                                .on_click(move |_, _, cx| {
                                    let _ = view_default.update(cx, |this, cx| {
                                        this.set_store_default_account(
                                            runner,
                                            Some(account_id.clone()),
                                            cx,
                                        )
                                    });
                                }),
                        )
                    } else {
                        menu
                    };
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
            let show_set_default = several && !is_default;
            let set_default_id = format!("set-default-{}-{}", runner.id(), account.slot);
            let default_account_id = account.account_id.clone();
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .items_center()
                .when(show_set_default, |row| {
                    let selector = set_default_id.clone();
                    let account_id = default_account_id.clone();
                    row.child(
                        Button::new(ElementId::Name(set_default_id.clone().into()))
                            .debug_selector(move || selector.clone())
                            .small()
                            .outline()
                            .rounded(PILL)
                            .icon(IconName::Star)
                            .label(t("manage.accounts.set_default"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_store_default_account(
                                    runner,
                                    Some(account_id.clone()),
                                    cx,
                                );
                            })),
                    )
                })
                .when(
                    runner == Runner::Xbox
                        && account.slot == irori_core::store::MAIN_ACCOUNT
                        && crate::xbox::xbox_offline_available(cx),
                    |row| {
                        row.child(
                            Button::new("xbox-offline-play")
                                .small()
                                .ghost()
                                .rounded(PILL)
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
                        .rounded(PILL)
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
        } else if is_default && several {
            theme.primary.opacity(0.14)
        } else {
            theme.muted.opacity(0.55)
        };
        let avatar_border = if warn {
            theme.warning.opacity(0.32)
        } else if is_default && several {
            theme.primary.opacity(0.34)
        } else {
            theme.border
        };
        let default_badge = (several && is_default && account.signed_in).then(|| {
            div()
                .px_1p5()
                .py_0p5()
                .rounded_full()
                .bg(theme.primary.opacity(0.14))
                .border_1()
                .border_color(theme.primary.opacity(0.28))
                .text_xs()
                .font_medium()
                .text_color(theme.primary)
                .child(t("manage.accounts.default_badge"))
        });
        let auto_switch_indicator = steam_auto_switch_ready.map(|ready| {
            let tip_id = ElementId::Name(
                format!("steam-autoswitch-{}-{}", runner.id(), account.slot).into(),
            );
            if ready {
                div()
                    .id(tip_id)
                    .px_1p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(theme.success.opacity(0.12))
                    .border_1()
                    .border_color(theme.success.opacity(0.24))
                    .text_xs()
                    .font_medium()
                    .text_color(theme.success)
                    .child(t("manage.accounts.steam_auto_switch_ready"))
                    .into_any_element()
            } else {
                let setup_selector =
                    format!("steam-autoswitch-setup-{}-{}", runner.id(), account.slot);
                let warning = theme.warning;
                h_flex()
                    .id(tip_id)
                    .debug_selector(move || setup_selector.clone())
                    .cursor_pointer()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(warning.opacity(0.14))
                    .border_1()
                    .border_color(warning.opacity(0.32))
                    .text_xs()
                    .font_medium()
                    .text_color(warning)
                    .hover(move |s| s.bg(warning.opacity(0.22)))
                    .tooltip(|window, cx| {
                        plain_tooltip(t("manage.accounts.steam_auto_switch_setup"), window, cx)
                    })
                    .on_click(|_, window, cx| {
                        window.open_alert_dialog(cx, |alert, _, _| {
                            alert
                                .title(t("manage.accounts.steam_auto_switch_dialog_title"))
                                .description(t("manage.accounts.steam_auto_switch_setup"))
                                .show_cancel(true)
                                .cancel_text(t("manage.login.cancel"))
                                .ok_text(t("manage.accounts.steam_auto_switch_open_steam"))
                                .on_ok(|_, _, cx| {
                                    cx.open_url("steam://open/main");
                                    true
                                })
                        });
                    })
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .xsmall()
                            .text_color(warning),
                    )
                    .child(t("manage.accounts.steam_auto_switch_action"))
                    .into_any_element()
            }
        });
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
                    } else if is_default && several {
                        theme.primary
                    } else {
                        theme.muted_foreground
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
                            .gap_1p5()
                            .min_w_0()
                            .child(div().text_sm().font_medium().truncate().child(name))
                            .children(default_badge)
                            .children(auto_switch_indicator),
                    )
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
