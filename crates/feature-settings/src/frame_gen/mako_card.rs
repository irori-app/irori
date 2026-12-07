//! MAKO Renderer and LSFG-VK configuration cards inside [`FrameGenPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_core::LsfgSettings;
use irori_ui::i18n::t;

use super::FrameGenPanel;
use super::logos::{logo_img, lsfg_logo, mako_logo};
use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, capsule_choice, group_panel};

impl FrameGenPanel {
    pub(super) fn render_mako_cards(
        &self,
        lsfg: &LsfgSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (border, primary, muted_fg) = {
            let th = cx.theme();
            (th.border, th.primary, th.muted_foreground)
        };
        let off_label = t("settings.framegen.method.none");

        let mode_switch = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("fg-mako-fixed")),
                    debug_id: "fg-mako-fixed".into(),
                    label: t("settings.framegen.mako.mode_fixed"),
                    tooltip: None,
                    selected: !lsfg.adaptive_mode,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.update_lsfg(cx, |s| s.adaptive_mode = false);
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("fg-mako-adaptive")),
                    debug_id: "fg-mako-adaptive".into(),
                    label: t("settings.framegen.mako.mode_adaptive"),
                    tooltip: None,
                    selected: lsfg.adaptive_mode,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.update_lsfg(cx, |s| s.adaptive_mode = true);
                    })),
                },
            ],
            false,
            cx,
        );

        let fg_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(logo_img(mako_logo()))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("settings.framegen.card.generation")),
                                ),
                        )
                        .child(mode_switch),
                )
                .when(!lsfg.adaptive_mode, |col| {
                    col.child(self.chip_row(
                        "mako-mult",
                        t("settings.framegen.multiplier"),
                        &[
                            ("2×".into(), 2u8),
                            ("3×".into(), 3),
                            ("4×".into(), 4),
                            ("5×".into(), 5),
                        ],
                        lsfg.multiplier.clamp(2, 5),
                        |this, v, cx| this.update_lsfg(cx, |s| s.multiplier = v),
                        cx,
                    ))
                })
                .when(lsfg.adaptive_mode, |col| {
                    col.child(self.chip_row(
                        "mako-target-fps",
                        t("settings.framegen.mako.target_fps"),
                        &[
                            ("60 FPS".into(), 60u16),
                            ("90 FPS".into(), 90),
                            ("120 FPS".into(), 120),
                            ("144 FPS".into(), 144),
                            ("165 FPS".into(), 165),
                            ("240 FPS".into(), 240),
                        ],
                        lsfg.target_fps,
                        |this, v, cx| this.update_lsfg(cx, |s| s.target_fps = v),
                        cx,
                    ))
                })
                .child(self.chip_row(
                    "mako-flow",
                    t("settings.framegen.flow_scale"),
                    &[
                        ("25%".into(), 25u8),
                        ("50%".into(), 50),
                        ("75%".into(), 75),
                        ("85%".into(), 85),
                        ("100%".into(), 100),
                    ],
                    lsfg.flow_scale,
                    |this, v, cx| this.update_lsfg(cx, |s| s.flow_scale = v),
                    cx,
                ))
                .child(self.chip_row(
                    "mako-headroom",
                    t("settings.framegen.mako.gpu_headroom"),
                    &[
                        (off_label.clone(), 0u8),
                        ("5%".into(), 5),
                        ("10%".into(), 10),
                        ("15%".into(), 15),
                        ("20%".into(), 20),
                    ],
                    lsfg.gpu_headroom_percent,
                    |this, v, cx| this.update_lsfg(cx, |s| s.gpu_headroom_percent = v),
                    cx,
                ))
                .child(self.chip_row(
                    "mako-base-cap",
                    t("settings.framegen.mako.base_fps_cap"),
                    &[
                        (off_label.clone(), 0u16),
                        ("30".into(), 30),
                        ("40".into(), 40),
                        ("45".into(), 45),
                        ("60".into(), 60),
                        ("72".into(), 72),
                        ("90".into(), 90),
                    ],
                    lsfg.base_fps_cap,
                    |this, v, cx| this.update_lsfg(cx, |s| s.base_fps_cap = v),
                    cx,
                ))
                .child(self.chip_row(
                    "mako-refresh",
                    t("settings.framegen.mako.refresh_threshold"),
                    &[
                        (off_label.clone(), 0u16),
                        ("60 Hz".into(), 60),
                        ("90 Hz".into(), 90),
                        ("120 Hz".into(), 120),
                        ("144 Hz".into(), 144),
                    ],
                    lsfg.refresh_threshold,
                    |this, v, cx| this.update_lsfg(cx, |s| s.refresh_threshold = v),
                    cx,
                ))
                .child(
                    v_flex()
                        .w_full()
                        .pt_2p5()
                        .border_t_1()
                        .border_color(border)
                        .gap_2p5()
                        .child(self.toggle_row(
                            "fg-mako-perf",
                            t("settings.framegen.performance_mode"),
                            t("settings.framegen.performance_mode_help"),
                            lsfg.performance_mode,
                            |this, on, cx| this.update_lsfg(cx, |s| s.performance_mode = on),
                            cx,
                        ))
                        .child(self.toggle_row(
                            "fg-mako-ultra",
                            t("settings.framegen.mako.ultra_perf"),
                            t("settings.framegen.mako.ultra_perf_help"),
                            lsfg.ultra_performance,
                            |this, on, cx| this.update_lsfg(cx, |s| s.ultra_performance = on),
                            cx,
                        ))
                        .child(self.toggle_row(
                            "fg-mako-fp16",
                            t("settings.framegen.mako.fp16"),
                            t("settings.framegen.mako.fp16_help"),
                            lsfg.fp16_acceleration,
                            |this, on, cx| this.update_lsfg(cx, |s| s.fp16_acceleration = on),
                            cx,
                        ))
                        .child(self.toggle_row(
                            "fg-mako-live",
                            t("settings.framegen.mako.live_switch"),
                            t("settings.framegen.mako.live_switch_help"),
                            lsfg.live_fg_switch,
                            |this, on, cx| this.update_lsfg(cx, |s| s.live_fg_switch = on),
                            cx,
                        )),
                ),
        );

        let scaling_method = lsfg.scaling_method.as_str();
        let scaling_methods: Vec<(SharedString, &'static str)> = vec![
            (off_label, ""),
            ("NIS".into(), "nis"),
            ("FSR".into(), "fsr"),
            ("SGSM".into(), "sgsm"),
            ("Bicubic".into(), "bicubic"),
            ("Catmull-Rom".into(), "catmull_rom"),
            ("Bilinear".into(), "bilinear"),
        ];
        let scaling_active = !scaling_method.is_empty();
        let scaling_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::Scaling).small().text_color(primary))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("settings.framegen.mako.spatial_scaling")),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(t("settings.framegen.mako.spatial_scaling_help")),
                        ),
                )
                .child(
                    h_flex().w_full().flex_wrap().gap_1p5().children(
                        scaling_methods
                            .into_iter()
                            .enumerate()
                            .map(|(ix, (label, val))| {
                                let active = scaling_method.eq_ignore_ascii_case(val);
                                let id = ElementId::Name(format!("fg-mako-scale-{ix}").into());
                                let btn = if active {
                                    Button::new(id).primary()
                                } else {
                                    Button::new(id).outline()
                                };
                                let val_str = val.to_string();
                                btn.xsmall().rounded(CAPSULE_RADIUS).label(label).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let v = val_str.clone();
                                        this.update_lsfg(cx, |s| s.scaling_method = v);
                                    }),
                                )
                            }),
                    ),
                )
                .when(scaling_active, |col| {
                    col.child(self.chip_row(
                        "mako-scale-factor",
                        t("settings.framegen.mako.scaling_factor"),
                        &[
                            ("1.25×".into(), 125u16),
                            ("1.50×".into(), 150),
                            ("1.75×".into(), 175),
                            ("2.00×".into(), 200),
                            ("2.50×".into(), 250),
                            ("3.00×".into(), 300),
                        ],
                        lsfg.scaling_factor,
                        |this, v, cx| this.update_lsfg(cx, |s| s.scaling_factor = v),
                        cx,
                    ))
                    .child(self.chip_row(
                        "mako-scale-sharp",
                        t("settings.framegen.mako.sharpness"),
                        &[
                            ("20%".into(), 20u8),
                            ("40%".into(), 40),
                            ("60%".into(), 60),
                            ("80%".into(), 80),
                            ("100%".into(), 100),
                        ],
                        lsfg.scaling_sharpness,
                        |this, v, cx| this.update_lsfg(cx, |s| s.scaling_sharpness = v),
                        cx,
                    ))
                }),
        );

        v_flex()
            .w_full()
            .gap_3()
            .child(fg_card)
            .child(scaling_card)
            .into_any_element()
    }

    pub(super) fn render_lsfg_card(
        &self,
        lsfg: &LsfgSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        group_panel(cx)
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(logo_img(lsfg_logo()))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(SharedString::new_static("LSFG-VK")),
                            ),
                    )
                    .child(self.chip_row(
                        "lsfg-mult",
                        t("settings.framegen.multiplier"),
                        &[
                            ("2×".into(), 2u8),
                            ("3×".into(), 3),
                            ("4×".into(), 4),
                            ("5×".into(), 5),
                            ("8×".into(), 8),
                        ],
                        lsfg.multiplier.clamp(2, 20),
                        |this, v, cx| this.update_lsfg(cx, |s| s.multiplier = v),
                        cx,
                    ))
                    .child(self.chip_row(
                        "lsfg-flow",
                        t("settings.framegen.flow_scale"),
                        &[
                            ("25%".into(), 25u8),
                            ("50%".into(), 50),
                            ("75%".into(), 75),
                            ("85%".into(), 85),
                            ("100%".into(), 100),
                        ],
                        lsfg.flow_scale,
                        |this, v, cx| this.update_lsfg(cx, |s| s.flow_scale = v),
                        cx,
                    ))
                    .child(self.toggle_row(
                        "fg-lsfg-perf",
                        t("settings.framegen.performance_mode"),
                        t("settings.framegen.performance_mode_help"),
                        lsfg.performance_mode,
                        |this, on, cx| this.update_lsfg(cx, |s| s.performance_mode = on),
                        cx,
                    )),
            )
            .into_any_element()
    }
}
