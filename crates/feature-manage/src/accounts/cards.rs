//! Account row and opt-in store toggle rendering for the Stores Hub.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{Runner, StoreAccount};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, PillTone, pill_div};
use irori_ui::deals_steam_hooks::open_steam_url;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, danger_menu_item, legible};
use irori_ui::theme::UiColors;

use crate::common::{backend_op, plain_tooltip};
use crate::login::open_account_login_dialog;

use super::AccountsView;
use super::model::*;
use super::widgets::tip_wrap;

impl AccountsView {
    pub(super) fn turn_off_button(runner: Runner) -> Option<AnyElement> {
        store_is_opt_in(runner.clone()).then(|| {
            let id: SharedString = format!("turn-off-{}", runner.id()).into();
            tip_wrap(
                format!("turn-off-tip-{}", runner.id()).into(),
                t("manage.accounts.turn_off_tooltip"),
                CapsuleBtn {
                    debug_id: Some(id.clone()),
                    icon: Some(IconName::PowerOff),
                    label: Some(t("manage.accounts.turn_off")),
                    on_click: Some(Box::new(move |_, _, cx| {
                        let runner = runner.clone();
                        backend_op(cx, move |b| {
                            b.settings
                                .update_app(|s| set_store_enabled(s, &runner, false))
                        })
                    })),
                    ..CapsuleBtn::new(ElementId::Name(id), CapsuleBtnVariant::Ghost)
                }
                .into_any_element(),
            )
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
        let c = UiColors::of(cx);
        let name = account_name(account);
        let (detail, warn) = account_summary(account);
        let actions = self.account_actions(runner.clone(), account, several, is_default, cx);
        let default_badge = (several && is_default && account.signed_in)
            .then(|| Pill::tonal(t("manage.accounts.default_badge"), PillTone::Primary));
        let auto_switch_indicator = steam_auto_switch_ready.map(|ready| {
            let tip_id = ElementId::Name(
                format!("steam-autoswitch-{}-{}", runner.id(), account.slot).into(),
            );
            if ready {
                pill_div(
                    t("manage.accounts.steam_auto_switch_ready"),
                    PillTone::Success,
                    None,
                    false,
                    cx,
                )
                .id(tip_id)
                .into_any_element()
            } else {
                let setup_selector =
                    format!("steam-autoswitch-setup-{}-{}", runner.id(), account.slot);
                let warning = c.warning;
                pill_div(
                    t("manage.accounts.steam_auto_switch_action"),
                    PillTone::Warning,
                    Some(IconName::TriangleAlert),
                    false,
                    cx,
                )
                .id(tip_id)
                .debug_selector(move || setup_selector.clone())
                .cursor_pointer()
                .hover(move |s| s.bg(warning.opacity(0.24)))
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
                                open_steam_url("steam://open/main", cx);
                                true
                            })
                    });
                })
                .into_any_element()
            }
        });
        let id = format!("account-{}-{}", runner.id(), account.slot);
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .flex_wrap()
            .gap_2()
            .px_3p5()
            .py_3()
            .when(warn, |row| row.bg(c.warning.opacity(0.08)))
            .items_center()
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(10.))
                    .items_center()
                    .gap_2()
                    .children(account_initial(account, runner, cx))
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
                                    .text_color(if warn { c.warning } else { c.muted })
                                    .child(detail),
                            ),
                    ),
            )
            .child(actions)
            .into_any_element()
    }

    fn account_actions(
        &self,
        runner: Runner,
        account: &StoreAccount,
        several: bool,
        is_default: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = (runner.clone(), account.slot.clone());
        let refreshing = self.refreshing.contains(&key) || self.syncing_all;
        let logging_out = self.logging_out.contains(&key);
        let disconnecting = self.disconnecting_all || self.disconnecting.contains(&runner);
        let busy = refreshing || logging_out || disconnecting;
        let login = |id: &'static str, label: SharedString, primary: bool| {
            let slot = account.slot.clone();
            let login_runner = runner.clone();
            CapsuleBtn {
                icon: Some(IconName::LogIn),
                label: Some(label),
                disabled: !self.online || disconnecting,
                tooltip: (!self.online).then(|| t("manage.accounts.offline")),
                on_click: Some(Box::new(move |_, window, cx| {
                    open_account_login_dialog(login_runner.clone(), Some(slot.clone()), window, cx)
                })),
                ..CapsuleBtn::new(
                    id.into(),
                    if primary {
                        CapsuleBtnVariant::Primary
                    } else {
                        CapsuleBtnVariant::Outline
                    },
                )
            }
        };
        let account_overflow = {
            let view = cx.entity().downgrade();
            let account = account.clone();
            let menu_runner = runner.clone();
            let menu_debug = format!("acc-more-{}-{}", runner.id(), account.slot);
            let menu_id = ElementId::Name(menu_debug.clone().into());
            let show_set_default = several && account.signed_in && !is_default;
            let reauthenticate = crate::store_profile::shared(&runner)
                && account.signed_in
                && account.expired.is_none()
                && self.online
                && !busy;
            let menu_label: SharedString = format!(
                "{} · {}",
                t("manage.accounts.account_actions"),
                account_name(&account)
            )
            .into();
            Button::new(menu_id)
                .debug_selector(move || menu_debug.clone())
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Ellipsis)
                .accessibility_label(menu_label.clone())
                .tooltip(menu_label)
                .loading(logging_out)
                .disabled(logging_out || disconnecting)
                .dropdown_menu(move |mut menu, _, cx| {
                    let theme = cx.theme();
                    let star_c = legible(theme.warning, &[theme.popover], ICON_CONTRAST, cx);
                    let danger_c = legible(theme.danger, &[theme.popover], ICON_CONTRAST, cx);
                    if show_set_default {
                        let v = view.clone();
                        let account_id = account.account_id.clone();
                        let value = menu_runner.clone();
                        menu = menu
                            .item(
                                PopupMenuItem::new(t("manage.accounts.set_default"))
                                    .icon(Icon::new(IconName::Star).text_color(star_c))
                                    .on_click(move |_, _, cx| {
                                        let _ = v.update(cx, |this, cx| {
                                            this.set_store_default_account(
                                                value.clone(),
                                                Some(account_id.clone()),
                                                cx,
                                            )
                                        });
                                    }),
                            )
                            .separator();
                    }
                    if reauthenticate {
                        menu = menu
                            .item(reauthenticate_item(
                                menu_runner.clone(),
                                account.slot.clone(),
                            ))
                            .separator();
                    }
                    let v = view.clone();
                    let acc = account.clone();
                    let value = menu_runner.clone();
                    menu.item(
                        danger_menu_item(
                            t("manage.accounts.logout"),
                            Icon::new(IconName::LogOut).text_color(danger_c),
                            busy,
                        )
                        .on_click(move |_, window, cx| {
                            let _ = v.update(cx, |this, cx| {
                                this.confirm_logout(value.clone(), acc.clone(), several, window, cx)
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
            let set_default_id: SharedString =
                format!("set-default-{}-{}", runner.id(), account.slot).into();
            let default_account_id = account.account_id.clone();
            let default_runner = runner.clone();
            let refresh_runner = runner.clone();
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .items_center()
                .when(show_set_default, |row| {
                    let account_id = default_account_id.clone();
                    row.child(CapsuleBtn {
                        debug_id: Some(set_default_id.clone()),
                        disabled: logging_out || disconnecting,
                        icon: Some(IconName::Star),
                        label: Some(t("manage.accounts.set_default")),
                        on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                            this.set_store_default_account(
                                default_runner.clone(),
                                Some(account_id.clone()),
                                cx,
                            );
                        }))),
                        ..CapsuleBtn::new(
                            ElementId::Name(set_default_id.clone()),
                            CapsuleBtnVariant::Outline,
                        )
                    })
                })
                .when(
                    runner == Runner::Xbox
                        && account.slot == irori_core::store::MAIN_ACCOUNT
                        && crate::xbox::xbox_offline_available(cx),
                    |row| {
                        row.child(CapsuleBtn {
                            icon: Some(IconName::HardDrive),
                            on_click: Some(Box::new(|_, window, cx| {
                                crate::xbox::open_offline_play_dialog(window, cx)
                            })),
                            ..CapsuleBtn::ghost(
                                "xbox-offline-play",
                                t("manage.xbox.offline.button"),
                            )
                        })
                    },
                )
                .child(CapsuleBtn {
                    debug_id: Some(format!("acc-refresh-{}-{}", runner.id(), account.slot).into()),
                    icon: Some(IconName::RefreshCw),
                    a11y_label: Some(t("manage.accounts.refresh")),
                    tooltip: Some(if self.online {
                        t("manage.accounts.refresh")
                    } else {
                        t("manage.accounts.offline")
                    }),
                    loading: refreshing,
                    disabled: !self.online || busy,
                    on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                        this.refresh(refresh_runner.clone(), slot.clone(), window, cx)
                    }))),
                    ..CapsuleBtn::new("refresh".into(), CapsuleBtnVariant::Outline)
                })
                .child(account_overflow)
        } else {
            h_flex()
                .gap_1()
                .items_center()
                .child(login("login", t("manage.accounts.login"), false))
        };
        actions
            .max_w_full()
            .flex_wrap()
            .justify_end()
            .into_any_element()
    }
}

fn reauthenticate_item(runner: Runner, slot: String) -> PopupMenuItem {
    PopupMenuItem::new(t("manage.accounts.login_again"))
        .icon(Icon::new(IconName::LogIn))
        .on_click(move |_, window, cx| {
            open_account_login_dialog(runner.clone(), Some(slot.clone()), window, cx)
        })
}

fn account_summary(account: &StoreAccount) -> (SharedString, bool) {
    if account.expired.is_some() {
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
    }
}

fn account_initial(
    account: &StoreAccount,
    runner: Runner,
    cx: &gpui_kit::App,
) -> Option<AnyElement> {
    if !account.signed_in {
        return None;
    }
    let initial = account.display_name.trim().chars().next()?;
    let tone = store_accent(runner, cx);
    Some(
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(gpui_kit::rems(2.35))
            .flex_shrink_0()
            .rounded_full()
            .bg(tone.opacity(0.16))
            .border_1()
            .border_color(tone.opacity(0.4))
            .text_color(cx.theme().foreground)
            .text_lg()
            .font_semibold()
            .child(initial.to_uppercase().to_string())
            .into_any_element(),
    )
}
