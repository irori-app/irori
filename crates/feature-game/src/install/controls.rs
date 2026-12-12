//! Platform and account capsule rail selectors for [`InstallSheet`].

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, Role, SharedString,
    Styled, div,
};
use irori_core::InstallPlatform;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::InstallSheet;
use crate::i18n::platform_label;

impl InstallSheet {
    fn platform_chip_label(platform: InstallPlatform) -> (IconName, SharedString) {
        let native = irori_core::HostPlatform::current().native();
        match platform {
            InstallPlatform::Linux if native == InstallPlatform::Linux => (
                IconName::Terminal,
                t_args(
                    "game.install.native",
                    &[("platform", &platform_label(platform))],
                ),
            ),
            InstallPlatform::Mac if native == InstallPlatform::Mac => (
                IconName::Monitor,
                t_args(
                    "game.install.native",
                    &[("platform", &platform_label(platform))],
                ),
            ),
            InstallPlatform::Windows if platform.needs_wine() => {
                (IconName::AppWindow, t("game.install.windows_wine"))
            }
            InstallPlatform::Windows => (IconName::AppWindow, platform_label(platform)),
            InstallPlatform::Browser => (IconName::Globe, platform_label(platform)),
            _ => (IconName::Monitor, platform_label(platform)),
        }
    }

    pub(super) fn render_platform(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.id.runner == irori_core::Runner::Emulation
            || self.platforms.len() < 2
            || self.is_modify()
        {
            return None;
        }
        let theme = cx.theme();
        let active_bg = theme.primary.opacity(0.16);
        let active_border = theme.primary.opacity(0.65);
        let active_fg = legible(
            theme.primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let hover_bg = theme.secondary.opacity(0.8);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let border = irori_ui::surface::hairline_color(cx);
        let seg_bg = theme.secondary.opacity(0.55);

        let buttons = self.platforms.iter().enumerate().map(|(ix, &p)| {
            let active = p == self.platform;
            let (icon, label) = Self::platform_chip_label(p);
            h_flex()
                .id(("install-platform-opt", ix))
                .role(Role::Button)
                .keyboard_focusable(cx)
                .cursor_pointer()
                .items_center()
                .justify_center()
                .gap_1p5()
                .px_3()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .when(active, |el| {
                    el.bg(active_bg)
                        .border_color(active_border)
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!active, |el| {
                    el.border_color(gpui_kit::transparent_black())
                        .text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .child(Icon::new(icon).xsmall())
                .child(label)
                .on_action(cx.listener(move |this, _: &Confirm, window, cx| {
                    this.set_platform(p, window, cx);
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_platform(p, window, cx);
                }))
        });

        Some(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .flex_wrap()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(IconName::Gamepad2).small().text_color(muted))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("game.common.platform")),
                        ),
                )
                .child(
                    h_flex()
                        .p_0p5()
                        .gap_0p5()
                        .rounded_full()
                        .bg(seg_bg)
                        .border_1()
                        .border_color(border)
                        .children(buttons),
                )
                .into_any_element(),
        )
    }

    /// Which account installs a game several accounts own. Updates and
    /// launches use the same account afterwards.
    pub(super) fn render_account(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.owners.is_empty() {
            return None;
        }
        let owners = self.owners.clone();
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let border = irori_ui::surface::hairline_color(cx);
        let active_bg = theme.primary.opacity(0.16);
        let active_border = theme.primary.opacity(0.65);
        let active_fg = legible(
            theme.primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let hover_bg = theme.secondary.opacity(0.8);
        let hint = t("game.install.account_hint");
        Some(
            h_flex()
                .debug_selector(|| "install-account".into())
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .flex_wrap()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::new(IconName::Users).small().text_color(muted))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("game.info.account")),
                        )
                        .child(
                            div()
                                .id("install-account-hint")
                                .text_color(muted)
                                .hover(move |s| s.text_color(fg))
                                .tooltip(move |window, cx| {
                                    Tooltip::new(hint.clone()).build(window, cx)
                                })
                                .child(Icon::new(IconName::Info).xsmall()),
                        ),
                )
                .child(
                    h_flex()
                        .p_0p5()
                        .gap_0p5()
                        .rounded_full()
                        .bg(theme.secondary.opacity(0.55))
                        .border_1()
                        .border_color(border)
                        .children(owners.into_iter().enumerate().map(|(ix, (id, name))| {
                            let active = self.account.as_ref() == Some(&id);
                            let pick_id = id.clone();
                            let act_id = id;
                            h_flex()
                                .id(("install-account-opt", ix))
                                .role(Role::Button)
                                .keyboard_focusable(cx)
                                .cursor_pointer()
                                .px_3()
                                .py_1()
                                .rounded_full()
                                .border_1()
                                .text_xs()
                                .when(active, |el| {
                                    el.bg(active_bg)
                                        .border_color(active_border)
                                        .text_color(active_fg)
                                        .font_semibold()
                                })
                                .when(!active, |el| {
                                    el.border_color(gpui_kit::transparent_black())
                                        .text_color(muted)
                                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                                })
                                .child(name)
                                .on_action(cx.listener(move |this, _: &Confirm, _, cx| {
                                    this.account = Some(act_id.clone());
                                    cx.notify();
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.account = Some(pick_id.clone());
                                    cx.notify();
                                }))
                        })),
                )
                .into_any_element(),
        )
    }
}
