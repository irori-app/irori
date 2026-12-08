//! AFMF (`afmf-linux` / `VK_LAYER_AFMF`) configuration cards inside
//! [`FrameGenPanel`], covering Performance & Motion, Cadence & Pacing,
//! Optimizations & Pipeline, and Diagnostics.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
};
use irori_core::AfmfSettings;
use irori_ui::i18n::t;

use super::FrameGenPanel;
use super::logos::{afmf_logo, logo_img};
use crate::widgets::group_panel;

impl FrameGenPanel {
    pub(super) fn render_afmf_cards(
        &self,
        afmf: &AfmfSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (border, primary, muted_fg) = {
            let th = cx.theme();
            (th.border, th.primary, th.muted_foreground)
        };
        let auto_label = t("settings.framegen.afmf.auto");
        let off_label = t("settings.framegen.method.none");

        let perf_mode = match afmf.performance_mode.trim().to_ascii_lowercase().as_str() {
            "quality" => "quality",
            "performance" => "performance",
            _ => "",
        };
        let search_mode = match afmf.search_mode.trim().to_ascii_lowercase().as_str() {
            "standard" => "standard",
            "high" => "high",
            _ => "",
        };
        let fast_motion = if afmf
            .fast_motion_response
            .trim()
            .eq_ignore_ascii_case("repeat")
        {
            "repeat"
        } else {
            ""
        };
        let present_mode = if afmf.present_mode.trim().eq_ignore_ascii_case("keep") {
            "keep"
        } else {
            ""
        };
        let log_level = match afmf.log_level.trim().to_ascii_lowercase().as_str() {
            "error" => "error",
            "warn" => "warn",
            "info" => "info",
            "debug" => "debug",
            _ => "",
        };

        let motion_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(logo_img(afmf_logo()))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("settings.framegen.afmf.card.motion")),
                        ),
                )
                .child(self.chip_row(
                    "afmf-perf",
                    t("settings.framegen.afmf.performance_mode"),
                    &[
                        (auto_label.clone(), ""),
                        (t("settings.framegen.afmf.mode_quality"), "quality"),
                        (t("settings.framegen.afmf.mode_performance"), "performance"),
                    ],
                    perf_mode,
                    |this, v, cx| this.update_afmf(cx, |s| s.performance_mode = v.into()),
                    cx,
                ))
                .child(self.chip_row(
                    "afmf-search",
                    t("settings.framegen.afmf.search_mode"),
                    &[
                        (auto_label.clone(), ""),
                        (t("settings.framegen.afmf.search_standard"), "standard"),
                        (t("settings.framegen.afmf.search_high"), "high"),
                    ],
                    search_mode,
                    |this, v, cx| this.update_afmf(cx, |s| s.search_mode = v.into()),
                    cx,
                ))
                .child(self.chip_row(
                    "afmf-fast-motion",
                    t("settings.framegen.afmf.fast_motion"),
                    &[
                        (t("settings.framegen.afmf.fast_blend"), ""),
                        (t("settings.framegen.afmf.fast_repeat"), "repeat"),
                    ],
                    fast_motion,
                    |this, v, cx| this.update_afmf(cx, |s| s.fast_motion_response = v.into()),
                    cx,
                )),
        );

        let pacing_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(IconName::Gauge).small().text_color(primary))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("settings.framegen.afmf.card.pacing")),
                        ),
                )
                .child(self.toggle_row(
                    "fg-afmf-pacing",
                    t("settings.framegen.afmf.frame_pacing"),
                    t("settings.framegen.afmf.frame_pacing_help"),
                    afmf.frame_pacing,
                    |this, on, cx| this.update_afmf(cx, |s| s.frame_pacing = on),
                    cx,
                ))
                .child(self.toggle_row(
                    "fg-afmf-governor",
                    t("settings.framegen.afmf.gpu_governor"),
                    t("settings.framegen.afmf.gpu_governor_help"),
                    afmf.gpu_governor,
                    |this, on, cx| this.update_afmf(cx, |s| s.gpu_governor = on),
                    cx,
                ))
                .child(
                    v_flex()
                        .w_full()
                        .pt_2p5()
                        .border_t_1()
                        .border_color(border)
                        .gap_3()
                        .child(self.chip_row(
                            "afmf-present",
                            t("settings.framegen.afmf.present_mode"),
                            &[
                                (auto_label.clone(), ""),
                                (t("settings.framegen.afmf.present_keep"), "keep"),
                            ],
                            present_mode,
                            |this, v, cx| this.update_afmf(cx, |s| s.present_mode = v.into()),
                            cx,
                        ))
                        .child(self.chip_row(
                            "afmf-min-fps",
                            t("settings.framegen.afmf.min_fps"),
                            &[
                                (off_label.clone(), 0u16),
                                ("20 FPS".into(), 20),
                                ("30 FPS".into(), 30),
                                ("40 FPS".into(), 40),
                                ("45 FPS".into(), 45),
                                ("60 FPS".into(), 60),
                            ],
                            afmf.min_fps,
                            |this, v, cx| this.update_afmf(cx, |s| s.min_fps = v),
                            cx,
                        )),
                ),
        );

        let pipeline_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::SlidersHorizontal)
                                .small()
                                .text_color(primary),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("settings.framegen.afmf.card.pipeline")),
                        ),
                )
                .child(self.toggle_row(
                    "fg-afmf-hud",
                    t("settings.framegen.afmf.hud_detect"),
                    t("settings.framegen.afmf.hud_detect_help"),
                    afmf.hud_detect,
                    |this, on, cx| this.update_afmf(cx, |s| s.hud_detect = on),
                    cx,
                ))
                .child(self.toggle_row(
                    "fg-afmf-gamescope",
                    t("settings.framegen.afmf.gamescope"),
                    t("settings.framegen.afmf.gamescope_help"),
                    afmf.gamescope_compat,
                    |this, on, cx| this.update_afmf(cx, |s| s.gamescope_compat = on),
                    cx,
                ))
                .child(self.toggle_row(
                    "fg-afmf-direct-in",
                    t("settings.framegen.afmf.direct_ingest"),
                    t("settings.framegen.afmf.direct_ingest_help"),
                    afmf.direct_ingest,
                    |this, on, cx| this.update_afmf(cx, |s| s.direct_ingest = on),
                    cx,
                ))
                .child(self.toggle_row(
                    "fg-afmf-direct-out",
                    t("settings.framegen.afmf.direct_output"),
                    t("settings.framegen.afmf.direct_output_help"),
                    afmf.direct_output,
                    |this, on, cx| this.update_afmf(cx, |s| s.direct_output = on),
                    cx,
                ))
                .child(self.toggle_row(
                    "fg-afmf-async",
                    t("settings.framegen.afmf.async_compute"),
                    t("settings.framegen.afmf.async_compute_help"),
                    afmf.async_compute,
                    |this, on, cx| this.update_afmf(cx, |s| s.async_compute = on),
                    cx,
                ))
                .child(
                    v_flex()
                        .w_full()
                        .pt_2p5()
                        .border_t_1()
                        .border_color(border)
                        .gap_1p5()
                        .child(self.chip_row(
                            "afmf-sad",
                            t("settings.framegen.afmf.static_block_sad"),
                            &[
                                (auto_label, 0u16),
                                ("16".into(), 16),
                                ("32".into(), 32),
                                ("64".into(), 64),
                                ("128".into(), 128),
                            ],
                            afmf.static_block_sad,
                            |this, v, cx| this.update_afmf(cx, |s| s.static_block_sad = v),
                            cx,
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(t("settings.framegen.afmf.static_block_sad_help")),
                        ),
                ),
        );

        let diag_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(IconName::Activity).small().text_color(primary))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("settings.framegen.afmf.card.diagnostics")),
                        ),
                )
                .child(self.chip_row(
                    "afmf-log",
                    t("settings.framegen.afmf.log_level"),
                    &[
                        (off_label, ""),
                        (SharedString::new_static("Error"), "error"),
                        (SharedString::new_static("Warn"), "warn"),
                        (SharedString::new_static("Info"), "info"),
                        (SharedString::new_static("Debug"), "debug"),
                    ],
                    log_level,
                    |this, v, cx| this.update_afmf(cx, |s| s.log_level = v.into()),
                    cx,
                ))
                .child(self.toggle_row(
                    "fg-afmf-profile",
                    t("settings.framegen.afmf.profiling"),
                    t("settings.framegen.afmf.profiling_help"),
                    afmf.profiling_timers,
                    |this, on, cx| this.update_afmf(cx, |s| s.profiling_timers = on),
                    cx,
                )),
        );

        v_flex()
            .w_full()
            .gap_3()
            .child(motion_card)
            .child(pacing_card)
            .child(pipeline_card)
            .child(diag_card)
            .into_any_element()
    }
}
