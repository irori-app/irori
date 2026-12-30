//! Per-game sandbox card and override persistence helper for [`SideloadDialog`].

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::Runner;
use irori_settings_schema::SandboxSettings;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::t;
use irori_ui::store_ports::sideload::SideloadPlatform;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::tooltip::plain as plain_tooltip;

use crate::dialogs::{CapsuleBtnExt as _, outline_btn};

use super::SideloadDialog;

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

pub(super) fn plan_sideload_sandbox_override(
    platform: SideloadPlatform,
    flatpak_mode: bool,
    chosen: SandboxSettings,
    store_default: SandboxSettings,
    had_override: bool,
    applies: bool,
) -> Option<Option<SandboxSettings>> {
    if platform == SideloadPlatform::Browser || flatpak_mode || !applies {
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
            && !self.s.flatpak_mode
            && !self.s.ms_store_mode
            && !self.is_not_installed_mode()
            && irori_runtime::sandbox::applies_to(&Runner::Sideload)
    }

    pub(super) fn with_sandbox_card(
        &self,
        launch_card: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.shows_sandbox_card() || !self.more {
            return launch_card;
        }
        v_flex()
            .w_full()
            .gap_3()
            .child(launch_card)
            .child(self.render_sandbox_card(cx))
            .into_any_element()
    }

    fn render_sandbox_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let (c, radius) = (UiColors::of(cx), cx.theme().radius);
        let customized = self.sandbox != self.sandbox_default;
        let badge = if customized {
            Pill::tonal(t("library.sideload.sandbox.custom"), PillTone::Info)
        } else {
            Pill::neutral(t("library.sideload.sandbox.from_default"))
        };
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
                    .child(icon_halo(IconName::Shield, c.success, rems(1.45), cx))
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(c.fg)
                            .child(t("library.sideload.sandbox.title")),
                    )
                    .child(badge),
            )
            .when(customized, |row| {
                row.child(
                    outline_btn(
                        "sideload-sandbox-reset",
                        t("library.sideload.sandbox.reset"),
                        cx.listener(|t, _, _, cx| {
                            t.sandbox = t.sandbox_default;
                            cx.notify();
                        }),
                    )
                    .with_size(Size::XSmall)
                    .with_icon(IconName::RotateCcw),
                )
            });
        let sw = |id: &'static str,
                  label,
                  checked,
                  f: fn(&mut SandboxSettings, bool),
                  cx: &mut Context<Self>| {
            Switch::new(id)
                .small()
                .checked(checked)
                .label(label)
                .on_change(cx.listener(move |t, v: &bool, _, cx| {
                    f(&mut t.sandbox, *v);
                    cx.notify();
                }))
        };
        let help = t("library.sideload.sandbox.help");
        v_flex()
            .id("sideload-sandbox-card")
            .w_full()
            .rounded(radius)
            .border_1()
            .border_color(c.hairline)
            .bg(c.secondary.opacity(0.42))
            .p_3()
            .gap_2()
            .tooltip(move |w, cx| plain_tooltip(help.clone(), w, cx))
            .child(header)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .child(sw(
                        "sideload-sandbox-no-network",
                        t("library.sideload.sandbox.no_network"),
                        self.sandbox.no_network,
                        |s, v| s.no_network = v,
                        cx,
                    ))
                    .child(sw(
                        "sideload-sandbox-no-home",
                        t("library.sideload.sandbox.no_home"),
                        self.sandbox.no_home,
                        |s, v| s.no_home = v,
                        cx,
                    )),
            )
            .into_any_element()
    }
}
