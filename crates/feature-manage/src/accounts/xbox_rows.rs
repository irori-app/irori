//! Xbox Live and Xbox market rows rendered inside the Xbox store card.

#[cfg(target_os = "linux")]
use gpui_kit::SharedString;
#[cfg(target_os = "linux")]
use gpui_kit::assets::IconName;
#[cfg(target_os = "linux")]
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
#[cfg(target_os = "linux")]
use gpui_kit::component::{Disableable as _, Icon};
#[cfg(target_os = "linux")]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div,
};
#[cfg(target_os = "linux")]
use irori_core::Runner;
use irori_ui::i18n::t;
#[cfg(target_os = "linux")]
use irori_ui::i18n::t_args;

use crate::common::info_tip;
#[cfg(target_os = "linux")]
use crate::login::open_login_dialog;

use super::AccountsView;

impl AccountsView {
    /// Optional Xbox Live account row embedded inside the Linux Xbox store
    /// card for playtime, achievements, friends, and played PC games.
    #[cfg(target_os = "linux")]
    pub(super) fn render_xbox_live_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let account = &self.xbox_live;
        if !account.available {
            return None;
        }
        let theme = cx.theme();
        let (muted, radius, background, border, warning, success) = (
            theme.muted_foreground,
            theme.radius,
            theme.background,
            theme.border,
            theme.warning,
            theme.success,
        );
        let sign_in = |id: &'static str, label: SharedString, primary: bool| {
            Button::new(id)
                .debug_selector(|| "launcher-xbox-sign-in".to_string())
                .small()
                .rounded(crate::common::PILL)
                .when(primary, |b| b.primary())
                .when(!primary, |b| b.outline())
                .icon(IconName::LogIn)
                .label(label)
                .disabled(!self.online)
                .on_click(|_, window, cx| {
                    crate::launchers::ensure_third_party_launchers_enabled(cx);
                    open_login_dialog(Runner::Launchers, window, cx);
                })
        };
        let row = match (&account.gamertag, &account.expired) {
            (Some(_), Some(_)) => h_flex()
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
                .border_color(warning)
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
                                .text_color(warning)
                                .child(t("manage.launchers.xbox.account.expired")),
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
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .rounded(radius)
                    .bg(background)
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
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
                                                    .debug_selector(|| {
                                                        "launcher-xbox-gamertag".to_string()
                                                    })
                                                    .child(name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(success)
                                                    .child(t("manage.accounts.xbox_live_title")),
                                            ),
                                    )
                                    .child(
                                        div().text_xs().text_color(muted).truncate().child(played),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                Button::new("launcher-xbox-friends")
                                    .debug_selector(|| "launcher-xbox-friends".to_string())
                                    .ghost()
                                    .small()
                                    .rounded(crate::common::PILL)
                                    .icon(IconName::Users)
                                    .label(t("manage.friends.button"))
                                    .on_click(|_, window, cx| {
                                        crate::friends::open_friends_dialog(
                                            crate::friends::FriendsSource::Xbox,
                                            window,
                                            cx,
                                        )
                                    }),
                            )
                            .child(
                                Button::new("launcher-xbox-sign-out")
                                    .ghost()
                                    .small()
                                    .rounded(crate::common::PILL)
                                    .icon(IconName::LogOut)
                                    .label(t("manage.launchers.xbox.account.sign_out"))
                                    .loading(self.xbox_live_signing_out)
                                    .disabled(self.xbox_live_signing_out)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.xbox_live_sign_out(window, cx)
                                    })),
                            ),
                    )
            }
            (None, _) => h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_2p5()
                .rounded(radius)
                .bg(background.opacity(0.6))
                .border_1()
                .border_color(border)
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
                                        .text_xs()
                                        .font_medium()
                                        .child(t("manage.accounts.xbox_live_title")),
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
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("manage.launchers.xbox.account.about")),
                        ),
                )
                .child(sign_in(
                    "xbox-live-sign-in",
                    t("manage.launchers.xbox.account.sign_in"),
                    false,
                )),
        };
        Some(row.into_any_element())
    }

    pub(super) fn render_xbox_market_row(&self, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, radius, background, border) = (
            theme.muted_foreground,
            theme.radius,
            theme.background,
            theme.border,
        );
        h_flex()
            .w_full()
            .gap_3()
            .px_3()
            .py_2()
            .items_center()
            .justify_between()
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
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(t("manage.accounts.xbox_market_label")),
                            )
                            .child(info_tip(
                                "xbox-market",
                                t("manage.accounts.xbox_market_tip"),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.accounts.xbox_market_help")),
                    ),
            )
            .child(
                div()
                    .w_20()
                    .debug_selector(|| "accounts-xbox-market".into())
                    .child(
                        Input::new(&self.xbox_market)
                            .id("accounts-xbox-market")
                            .aria_label(t("manage.accounts.xbox_market_label"))
                            .small(),
                    ),
            )
            .into_any_element()
    }
}
