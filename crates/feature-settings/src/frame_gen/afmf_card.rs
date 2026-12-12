//! AFMF (`afmf-linux` / `VK_LAYER_AFMF`) configuration cards inside
//! [`FrameGenPanel`], aligned with upstream defaults (`AFMF_GOVERNOR=1`,
//! `AFMF_DIRECT_INGEST=1`, `AFMF_ASYNC=1`, `AFMF_STATIC_BLOCK_SAD=128`,
//! numeric `AFMF_LOG=0..3`, and `AFMF_EXTRA_IMAGES`).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div, rems,
};
use irori_core::AfmfSettings;
use irori_ui::i18n::t;

use super::FrameGenPanel;

impl FrameGenPanel {
    pub(super) fn render_afmf_cards(
        &self,
        afmf: &AfmfSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
            "1" | "warn" => "1",
            "2" | "info" => "2",
            "3" | "debug" => "3",
            _ => "",
        };

        let motion_card = self.section_card(
            Some(t("settings.framegen.afmf.card.motion")),
            vec![
                Self::chip_row(
                    "afmf-perf",
                    t("settings.framegen.afmf.performance_mode"),
                    Some(t("settings.framegen.afmf.performance_mode_help")),
                    &[
                        (auto_label.clone(), ""),
                        (t("settings.framegen.afmf.mode_quality"), "quality"),
                        (t("settings.framegen.afmf.mode_performance"), "performance"),
                    ],
                    perf_mode,
                    |this, v, cx| this.update_afmf(cx, |s| s.performance_mode = v.into()),
                    cx,
                ),
                Self::chip_row(
                    "afmf-search",
                    t("settings.framegen.afmf.search_mode"),
                    Some(t("settings.framegen.afmf.search_mode_help")),
                    &[
                        (auto_label.clone(), ""),
                        (t("settings.framegen.afmf.search_standard"), "standard"),
                        (t("settings.framegen.afmf.search_high"), "high"),
                    ],
                    search_mode,
                    |this, v, cx| this.update_afmf(cx, |s| s.search_mode = v.into()),
                    cx,
                ),
                Self::chip_row(
                    "afmf-fast-motion",
                    t("settings.framegen.afmf.fast_motion"),
                    Some(t("settings.framegen.afmf.fast_motion_help")),
                    &[
                        (t("settings.framegen.afmf.fast_blend"), ""),
                        (t("settings.framegen.afmf.fast_repeat"), "repeat"),
                    ],
                    fast_motion,
                    |this, v, cx| this.update_afmf(cx, |s| s.fast_motion_response = v.into()),
                    cx,
                ),
            ],
            cx,
        );

        let pacing_card = self.section_card(
            Some(t("settings.framegen.afmf.card.pacing")),
            vec![
                self.toggle_row(
                    "fg-afmf-pacing",
                    t("settings.framegen.afmf.frame_pacing"),
                    t("settings.framegen.afmf.frame_pacing_help"),
                    afmf.frame_pacing,
                    |this, on, cx| this.update_afmf(cx, |s| s.frame_pacing = on),
                    cx,
                ),
                self.toggle_row(
                    "fg-afmf-governor",
                    t("settings.framegen.afmf.gpu_governor"),
                    t("settings.framegen.afmf.gpu_governor_help"),
                    afmf.gpu_governor,
                    |this, on, cx| this.update_afmf(cx, |s| s.gpu_governor = on),
                    cx,
                ),
                Self::chip_row(
                    "afmf-present",
                    t("settings.framegen.afmf.present_mode"),
                    Some(t("settings.framegen.afmf.present_mode_help")),
                    &[
                        (auto_label.clone(), ""),
                        (t("settings.framegen.afmf.present_keep"), "keep"),
                    ],
                    present_mode,
                    |this, v, cx| this.update_afmf(cx, |s| s.present_mode = v.into()),
                    cx,
                ),
                Self::chip_row(
                    "afmf-min-fps",
                    t("settings.framegen.afmf.min_fps"),
                    Some(t("settings.framegen.afmf.min_fps_help")),
                    &[
                        (off_label.clone(), 0u16),
                        ("20".into(), 20),
                        ("30".into(), 30),
                        ("40".into(), 40),
                        ("45".into(), 45),
                        ("60".into(), 60),
                    ],
                    afmf.min_fps,
                    |this, v, cx| this.update_afmf(cx, |s| s.min_fps = v),
                    cx,
                ),
            ],
            cx,
        );

        let pipeline_card = self.section_column(
            t("settings.framegen.afmf.card.pipeline"),
            vec![
                self.toggle_row(
                    "fg-afmf-hud",
                    t("settings.framegen.afmf.hud_detect"),
                    t("settings.framegen.afmf.hud_detect_help"),
                    afmf.hud_detect,
                    |this, on, cx| this.update_afmf(cx, |s| s.hud_detect = on),
                    cx,
                ),
                self.toggle_row(
                    "fg-afmf-gamescope",
                    t("settings.framegen.afmf.gamescope"),
                    t("settings.framegen.afmf.gamescope_help"),
                    afmf.gamescope_compat,
                    |this, on, cx| this.update_afmf(cx, |s| s.gamescope_compat = on),
                    cx,
                ),
                self.toggle_row(
                    "fg-afmf-direct-in",
                    t("settings.framegen.afmf.direct_ingest"),
                    t("settings.framegen.afmf.direct_ingest_help"),
                    afmf.direct_ingest,
                    |this, on, cx| this.update_afmf(cx, |s| s.direct_ingest = on),
                    cx,
                ),
                self.toggle_row(
                    "fg-afmf-direct-out",
                    t("settings.framegen.afmf.direct_output"),
                    t("settings.framegen.afmf.direct_output_help"),
                    afmf.direct_output,
                    |this, on, cx| this.update_afmf(cx, |s| s.direct_output = on),
                    cx,
                ),
                self.toggle_row(
                    "fg-afmf-async",
                    t("settings.framegen.afmf.async_compute"),
                    t("settings.framegen.afmf.async_compute_help"),
                    afmf.async_compute,
                    |this, on, cx| this.update_afmf(cx, |s| s.async_compute = on),
                    cx,
                ),
                Self::chip_row(
                    "afmf-extra-images",
                    t("settings.framegen.afmf.extra_images"),
                    Some(t("settings.framegen.afmf.extra_images_help")),
                    &[
                        (auto_label.clone(), 0u8),
                        ("1".into(), 1),
                        ("2".into(), 2),
                        ("4".into(), 4),
                        ("5".into(), 5),
                        ("8".into(), 8),
                    ],
                    afmf.extra_images,
                    |this, v, cx| this.update_afmf(cx, |s| s.extra_images = v),
                    cx,
                ),
                Self::chip_row(
                    "afmf-sad",
                    t("settings.framegen.afmf.static_block_sad"),
                    Some(t("settings.framegen.afmf.static_block_sad_help")),
                    &[
                        (off_label, 0u16),
                        ("32".into(), 32),
                        ("64".into(), 64),
                        (auto_label, 128),
                    ],
                    afmf.static_block_sad,
                    |this, v, cx| this.update_afmf(cx, |s| s.static_block_sad = v),
                    cx,
                ),
            ],
            cx,
        );

        let diag_card = self.section_column(
            t("settings.framegen.afmf.card.diagnostics"),
            vec![
                Self::chip_row(
                    "afmf-log",
                    t("settings.framegen.afmf.log_level"),
                    Some(t("settings.framegen.afmf.log_level_help")),
                    &[
                        (SharedString::new_static("Error"), ""),
                        (SharedString::new_static("Warn"), "1"),
                        (SharedString::new_static("Info"), "2"),
                        (SharedString::new_static("Debug"), "3"),
                    ],
                    log_level,
                    |this, v, cx| this.update_afmf(cx, |s| s.log_level = v.into()),
                    cx,
                ),
                self.toggle_row(
                    "fg-afmf-profile",
                    t("settings.framegen.afmf.profiling"),
                    t("settings.framegen.afmf.profiling_help"),
                    afmf.profiling_timers,
                    |this, on, cx| this.update_afmf(cx, |s| s.profiling_timers = on),
                    cx,
                ),
            ],
            cx,
        );

        let adv_overrides = usize::from(!afmf.hud_detect)
            + usize::from(afmf.gamescope_compat)
            + usize::from(!afmf.direct_ingest)
            + usize::from(afmf.direct_output)
            + usize::from(!afmf.async_compute)
            + usize::from(afmf.extra_images > 0)
            + usize::from(afmf.static_block_sad != 128)
            + usize::from(!log_level.is_empty())
            + usize::from(afmf.profiling_timers);

        let primary_bento = h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap_3p5()
            .child(div().flex_1().min_w(rems(20.5)).child(motion_card))
            .child(div().flex_1().min_w(rems(20.5)).child(pacing_card));

        let adv_bento = h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap_3p5()
            .child(div().flex_1().min_w(rems(20.5)).child(pipeline_card))
            .child(div().flex_1().min_w(rems(20.5)).child(diag_card))
            .into_any_element();

        v_flex()
            .w_full()
            .gap_3p5()
            .child(primary_bento)
            .child(self.advanced_disclosure("fg-afmf-advanced", adv_overrides, adv_bento, cx))
            .into_any_element()
    }
}
