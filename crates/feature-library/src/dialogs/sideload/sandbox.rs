//! Per-game sandbox card and override persistence helper for [`SideloadDialog`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use irori_core::{Runner, SandboxSettings};
use irori_sideload::SideloadPlatform;
use irori_ui::i18n::t;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};

use super::SideloadDialog;

/// Initial sandbox toggles for [`SideloadDialog`]: when the game has an
/// explicit `iroriSandbox` override use its effective settings, otherwise
/// inherit the `Added manually` (`Runner::Sideload`) store default.
pub(super) fn initial_sideload_sandbox(
    had_override: bool,
    effective: SandboxSettings,
    store_default: SandboxSettings,
) -> SandboxSettings {
    if had_override {
        effective
    } else {
        store_default
    }
}

/// Returns `Some(Some(sb))` to write an explicit per-game `iroriSandbox`
/// override, `Some(None)` to clear an existing override back to the store
/// default, or `None` when no settings write is needed.
pub(super) fn plan_sideload_sandbox_override(
    platform: SideloadPlatform,
    chosen: SandboxSettings,
    store_default: SandboxSettings,
    had_override: bool,
    applies: bool,
) -> Option<Option<SandboxSettings>> {
    if platform == SideloadPlatform::Browser || !applies {
        return had_override.then_some(None);
    }
    if chosen != store_default {
        Some(Some(chosen))
    } else if had_override {
        Some(None)
    } else {
        None
    }
}

impl SideloadDialog {
    pub(super) fn shows_sandbox_card(&self) -> bool {
        self.platform != SideloadPlatform::Browser
            && irori_runtime::sandbox::applies_to(Runner::Sideload)
    }

    pub(super) fn with_sandbox_card(
        &self,
        launch_card: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.shows_sandbox_card() {
            return launch_card;
        }
        v_flex()
            .w_full()
            .gap_3()
            .child(self.render_sandbox_card(cx))
            .child(launch_card)
            .into_any_element()
    }

    fn render_sandbox_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let customized = self.sandbox != self.sandbox_default;
        let hairline = irori_ui::surface::hairline_color(cx);
        let shield_color = legible(
            theme.success,
            &[theme.background, theme.secondary],
            ICON_CONTRAST,
            cx,
        );
        let (badge_bg, badge_fg, badge_text) = if customized {
            (
                theme.info.opacity(0.16),
                legible(theme.info, &[theme.background], TEXT_CONTRAST, cx),
                t("library.sideload.sandbox.custom"),
            )
        } else {
            (
                theme.muted.opacity(0.75),
                theme.muted_foreground,
                t("library.sideload.sandbox.from_default"),
            )
        };
        let badge = div()
            .flex_shrink_0()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(badge_bg)
            .border_1()
            .border_color(hairline)
            .text_xs()
            .font_medium()
            .text_color(badge_fg)
            .child(badge_text);

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_full()
                            .bg(theme.success.opacity(0.16))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Shield)
                                    .xsmall()
                                    .text_color(shield_color),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(theme.foreground)
                            .child(t("library.sideload.sandbox.title")),
                    )
                    .child(badge),
            )
            .when(customized, |row| {
                row.child(
                    Button::new("sideload-sandbox-reset")
                        .outline()
                        .xsmall()
                        .rounded_full()
                        .icon(IconName::RotateCcw)
                        .label(t("library.sideload.sandbox.reset"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sandbox = this.sandbox_default;
                            cx.notify();
                        })),
                )
            });

        let switches = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(
                Switch::new("sideload-sandbox-no-network")
                    .small()
                    .checked(self.sandbox.no_network)
                    .label(t("library.sideload.sandbox.no_network"))
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.sandbox.no_network = *checked;
                        cx.notify();
                    })),
            )
            .child(
                Switch::new("sideload-sandbox-no-home")
                    .small()
                    .checked(self.sandbox.no_home)
                    .label(t("library.sideload.sandbox.no_home"))
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.sandbox.no_home = *checked;
                        cx.notify();
                    })),
            );

        let help = t("library.sideload.sandbox.help");
        v_flex()
            .id("sideload-sandbox-card")
            .w_full()
            .rounded(theme.radius)
            .border_1()
            .border_color(hairline)
            .bg(theme.secondary.opacity(0.42))
            .p_3()
            .gap_2()
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(help.clone()).build(window, cx)
            })
            .child(header)
            .child(switches)
            .into_any_element()
    }
}
