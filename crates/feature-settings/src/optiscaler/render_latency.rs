//! Reflex, LatencyFlex, FSR 4 INT8, and RDNA 3 MLFG option helpers for
//! `OptiscalerPanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div, rems,
};
use irori_ui::i18n::t;

use crate::widgets::{SegmentedOption, capsule_choice, group_panel};

use super::OptiscalerPanel;

impl OptiscalerPanel {
    pub(super) fn render_latency_card(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let (border, muted_fg, primary) = {
            let th = cx.theme();
            (th.border, th.muted_foreground, th.primary)
        };

        let reflex_choice = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-reflex-auto")),
                    debug_id: "optiscaler-reflex-auto".into(),
                    label: t("settings.optiscaler.reflex.follow"),
                    tooltip: None,
                    selected: self.config.force_reflex == 0,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.force_reflex = 0;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-reflex-off")),
                    debug_id: "optiscaler-reflex-off".into(),
                    label: t("settings.optiscaler.reflex.disable"),
                    tooltip: None,
                    selected: self.config.force_reflex == 1,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.force_reflex = 1;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-reflex-on")),
                    debug_id: "optiscaler-reflex-on".into(),
                    label: t("settings.optiscaler.reflex.enable"),
                    tooltip: None,
                    selected: self.config.force_reflex == 2,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.force_reflex = 2;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
            ],
            busy,
            cx,
        );

        let lfx_mode_choice = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-lfx-conservative")),
                    debug_id: "optiscaler-lfx-conservative".into(),
                    label: t("settings.optiscaler.lfx.conservative"),
                    tooltip: None,
                    selected: self.config.latency_flex_mode == 0,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.latency_flex_mode = 0;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-lfx-aggressive")),
                    debug_id: "optiscaler-lfx-aggressive".into(),
                    label: t("settings.optiscaler.lfx.aggressive"),
                    tooltip: None,
                    selected: self.config.latency_flex_mode == 1,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.latency_flex_mode = 1;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-lfx-reflex")),
                    debug_id: "optiscaler-lfx-reflex".into(),
                    label: t("settings.optiscaler.lfx.reflex_ids"),
                    tooltip: None,
                    selected: self.config.latency_flex_mode == 2,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.latency_flex_mode = 2;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
            ],
            busy || !self.config.force_latency_flex,
            cx,
        );

        let body = v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child(t("settings.optiscaler.reflex.label")),
                    )
                    .child(reflex_choice)
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.optiscaler.reflex.help")),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(border.opacity(0.65))
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(t("settings.optiscaler.lfx.label")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(t("settings.optiscaler.lfx.help")),
                                    ),
                            )
                            .child(
                                Switch::new("optiscaler-force-lfx")
                                    .checked(self.config.force_latency_flex)
                                    .disabled(busy)
                                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                                        this.config.force_latency_flex = *on;
                                        this.config_initialized = true;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when(self.config.force_latency_flex, |col| {
                        col.child(lfx_mode_choice)
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(border.opacity(0.65))
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(t("settings.optiscaler.fsr4_i8.label")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(t("settings.optiscaler.fsr4_i8.help")),
                                    ),
                            )
                            .child(
                                Switch::new("optiscaler-force-fsr4-i8")
                                    .checked(self.config.force_fsr4_i8)
                                    .disabled(busy)
                                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                                        this.config.force_fsr4_i8 = *on;
                                        this.config_initialized = true;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(t("settings.optiscaler.mlfg_rdna3.label")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(t("settings.optiscaler.mlfg_rdna3.help")),
                                    ),
                            )
                            .child(
                                Switch::new("optiscaler-force-mlfg-rdna3")
                                    .checked(self.config.force_mlfg_rdna3)
                                    .disabled(busy)
                                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                                        this.config.force_mlfg_rdna3 = *on;
                                        this.config_initialized = true;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );

        group_panel(cx)
            .flex_1()
            .min_w(rems(16.))
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .gap_2()
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .child(Icon::new(IconName::Gauge).small().text_color(primary))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child(t("settings.optiscaler.card.latency")),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}
