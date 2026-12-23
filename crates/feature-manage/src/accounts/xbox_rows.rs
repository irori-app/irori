//! Xbox Live and Xbox market rows rendered inside the Xbox store card.

use gpui_kit::SharedString;
#[cfg(target_os = "linux")]
use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, rems,
};
#[cfg(target_os = "linux")]
use irori_core::Runner;
#[cfg(target_os = "linux")]
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill};
use irori_ui::i18n::t;
#[cfg(target_os = "linux")]
use irori_ui::i18n::t_args;
#[cfg(target_os = "linux")]
use irori_ui::surface::icon_halo;
#[cfg(target_os = "linux")]
use irori_ui::theme::UiColors;

use crate::common::{capsule_input, info_tip};
#[cfg(target_os = "linux")]
use crate::login::open_login_dialog;

use super::AccountsView;
use super::widgets::inner_row;

impl AccountsView {
    /// Optional Xbox Live account row embedded inside the Linux Xbox store
    /// card for playtime, achievements, friends, and played PC games.
    #[cfg(target_os = "linux")]
    pub(super) fn render_xbox_live_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let account = &self.xbox_live;
        if !account.available {
            return None;
        }
        let c = UiColors::of(cx);
        let sign_in = |id: &'static str, label: SharedString, primary: bool| CapsuleBtn {
            debug_id: Some("launcher-xbox-sign-in".into()),
            icon: Some(IconName::LogIn),
            label: Some(label),
            disabled: !self.online,
            on_click: Some(Box::new(|_, window, cx| {
                crate::launchers::ensure_third_party_launchers_enabled(cx);
                open_login_dialog(Runner::Launchers, window, cx);
            })),
            ..CapsuleBtn::new(
                id.into(),
                if primary {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                },
            )
        };
        let row = match (&account.gamertag, &account.expired) {
            (Some(_), Some(_)) => inner_row(cx)
                .px_3()
                .py_2p5()
                .bg(c.warning.opacity(0.08))
                .border_color(c.warning.opacity(0.32))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(
                            IconName::TriangleAlert,
                            c.warning,
                            rems(1.75),
                            cx,
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .child(t("manage.accounts.xbox_live_title")),
                                )
                                .child(
                                    div()
                                        .debug_selector(|| "launcher-xbox-expired".to_string())
                                        .text_xs()
                                        .text_color(c.warn_fg)
                                        .child(t("manage.launchers.xbox.account.expired")),
                                ),
                        ),
                )
                .child(sign_in(
                    "xbox-live-sign-in-again",
                    t("manage.launchers.xbox.account.sign_in_again"),
                    true,
                )),
            (Some(name), None) => {
                let played = match account.titles {
                    1 => t("manage.launchers.xbox.account.titles_one"),
                    n => t_args(
                        "manage.launchers.xbox.account.titles_other",
                        &[("count", &n.to_string())],
                    ),
                };
                inner_row(cx)
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(icon_halo(IconName::CircleUser, c.success, rems(2.0), cx))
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
                                                    .debug_selector(|| {
                                                        "launcher-xbox-gamertag".to_string()
                                                    })
                                                    .child(name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(c.success_fg)
                                                    .child(t("manage.accounts.xbox_live_title")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(c.muted)
                                            .truncate()
                                            .child(played),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .flex_shrink_0()
                            .child(CapsuleBtn {
                                debug_id: Some("launcher-xbox-friends".into()),
                                icon: Some(IconName::Users),
                                on_click: Some(Box::new(|_, window, cx| {
                                    irori_ui::hooks::open_friends_dialog(
                                        irori_ui::hooks::FriendsSourceKind::Xbox,
                                        window,
                                        cx,
                                    )
                                })),
                                ..CapsuleBtn::ghost(
                                    "launcher-xbox-friends",
                                    t("manage.friends.button"),
                                )
                            })
                            .child(CapsuleBtn {
                                icon: Some(IconName::LogOut),
                                loading: self.xbox_live_signing_out,
                                disabled: self.xbox_live_signing_out,
                                on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                                    this.xbox_live_sign_out(window, cx)
                                }))),
                                ..CapsuleBtn::ghost(
                                    "launcher-xbox-sign-out",
                                    t("manage.launchers.xbox.account.sign_out"),
                                )
                            }),
                    )
            }
            (None, _) => inner_row(cx)
                .px_3()
                .py_2p5()
                .bg(c.bg.opacity(0.6))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .child(t("manage.accounts.xbox_live_title")),
                        )
                        .child(Pill::neutral(t("manage.accounts.optional_badge")))
                        .child(info_tip(
                            "xbox-live-about",
                            t("manage.launchers.xbox.account.about"),
                            cx,
                        )),
                )
                .child(sign_in(
                    "xbox-live-sign-in",
                    t("manage.launchers.xbox.account.sign_in"),
                    false,
                )),
        };
        Some(row.into_any_element())
    }

    pub(super) fn render_xbox_market_row(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let combined_tip: SharedString = format!(
            "{}\n\n{}",
            t("manage.accounts.xbox_market_help"),
            t("manage.accounts.xbox_market_tip")
        )
        .into();
        inner_row(cx)
            .flex_nowrap()
            .px_3()
            .py_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .child(t("manage.accounts.xbox_market_label")),
                    )
                    .child(info_tip("xbox-market", combined_tip, cx)),
            )
            .child(
                div()
                    .id("accounts-xbox-market")
                    .w(rems(6.5))
                    .debug_selector(|| "accounts-xbox-market".into())
                    .child(capsule_input(
                        &self.xbox_market,
                        None,
                        true,
                        false,
                        window,
                        cx,
                    )),
            )
            .into_any_element()
    }
}
