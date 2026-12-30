//! LSFG-VK v2/2.1+ (LSFG 4.0 + HDR color management) and NVIDIA Smooth Motion
//! configuration cards inside [`FrameGenPanel`].

use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
};
use irori_settings_schema::{
    LSFG_COLOR_SPACE_DCIP3, LSFG_COLOR_SPACE_HDR10, LSFG_COLOR_SPACE_SCRGB, LSFG_MODEL_3_1,
    LSFG_MODEL_4_0, LSFG_TRANSFER_DCIP3, LSFG_TRANSFER_HLG, LSFG_TRANSFER_LINEAR, LSFG_TRANSFER_PQ,
    LSFG_TRANSFER_SCRGBNL, LsfgSettings,
};
use irori_ui::i18n::t;

use super::{FrameGenPanel, bento_pair};

impl FrameGenPanel {
    pub(super) fn render_lsfg_card(
        &self,
        lsfg: &LsfgSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let model = lsfg.normalized_lsfg_model();
        let color_space = lsfg.normalized_color_space();
        let transfer = lsfg.normalized_transfer_function();

        let mut fg_rows: Vec<AnyElement> = vec![
            Self::chip_row(
                "lsfg-model",
                t("settings.framegen.lsfg.model"),
                Some(t("settings.framegen.lsfg.model_help")),
                &[
                    (t("settings.framegen.lsfg.model_auto"), ""),
                    (SharedString::new_static("LSFG 4.0"), LSFG_MODEL_4_0),
                    (SharedString::new_static("LSFG 3.1"), LSFG_MODEL_3_1),
                ],
                model,
                |this, v, cx| this.update_lsfg(cx, |s| s.lsfg_model = v.into()),
                cx,
            ),
            Self::chip_row(
                "lsfg-mult",
                t("settings.framegen.multiplier"),
                Some(t("settings.framegen.multiplier_help")),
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
            ),
            Self::chip_row(
                "lsfg-flow",
                t("settings.framegen.flow_scale"),
                Some(t("settings.framegen.flow_scale_help")),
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
            ),
        ];
        if model != LSFG_MODEL_4_0 {
            fg_rows.push(self.toggle_row(
                "fg-lsfg-perf",
                t("settings.framegen.performance_mode"),
                t("settings.framegen.performance_mode_help"),
                lsfg.performance_mode,
                |this, on, cx| this.update_lsfg(cx, |s| s.performance_mode = on),
                cx,
            ));
        }
        let fg_card = self.section_card(Some(t("settings.framegen.card.generation")), fg_rows);

        let transfer_options: Vec<(SharedString, &'static str)> = match color_space {
            LSFG_COLOR_SPACE_SCRGB => vec![
                (
                    t("settings.framegen.lsfg.transfer_linear"),
                    LSFG_TRANSFER_LINEAR,
                ),
                (SharedString::new_static("scRGB-nl"), LSFG_TRANSFER_SCRGBNL),
            ],
            LSFG_COLOR_SPACE_HDR10 => vec![
                (SharedString::new_static("PQ"), LSFG_TRANSFER_PQ),
                (SharedString::new_static("HLG"), LSFG_TRANSFER_HLG),
                (
                    t("settings.framegen.lsfg.transfer_linear"),
                    LSFG_TRANSFER_LINEAR,
                ),
            ],
            LSFG_COLOR_SPACE_DCIP3 => vec![
                (SharedString::new_static("Gamma 2.6"), LSFG_TRANSFER_DCIP3),
                (
                    t("settings.framegen.lsfg.transfer_linear"),
                    LSFG_TRANSFER_LINEAR,
                ),
            ],
            _ => vec![
                (t("settings.framegen.lsfg.transfer_nonlinear"), ""),
                (
                    t("settings.framegen.lsfg.transfer_linear"),
                    LSFG_TRANSFER_LINEAR,
                ),
            ],
        };
        let active_transfer = if transfer_options.iter().any(|(_, val)| *val == transfer) {
            transfer
        } else {
            LsfgSettings::default_transfer_for_color_space(color_space)
        };

        let color_card = self.section_card(
            Some(t("settings.framegen.lsfg.card.color")),
            vec![
                Self::chip_row(
                    "lsfg-color-space",
                    t("settings.framegen.lsfg.color_space"),
                    Some(t("settings.framegen.lsfg.color_space_help")),
                    &[
                        (SharedString::new_static("sRGB"), ""),
                        (
                            SharedString::new_static("scRGB (HDR)"),
                            LSFG_COLOR_SPACE_SCRGB,
                        ),
                        (SharedString::new_static("HDR10"), LSFG_COLOR_SPACE_HDR10),
                        (SharedString::new_static("DCI-P3"), LSFG_COLOR_SPACE_DCIP3),
                    ],
                    color_space,
                    |this, space, cx| {
                        let next_transfer = LsfgSettings::default_transfer_for_color_space(space);
                        this.update_lsfg(cx, |s| {
                            s.color_space = space.into();
                            s.transfer_function = next_transfer.into();
                        });
                    },
                    cx,
                ),
                Self::chip_row(
                    "lsfg-transfer",
                    t("settings.framegen.lsfg.transfer_function"),
                    Some(t("settings.framegen.lsfg.transfer_function_help")),
                    &transfer_options,
                    active_transfer,
                    |this, tf, cx| this.update_lsfg(cx, |s| s.transfer_function = tf.into()),
                    cx,
                ),
            ],
        );

        let adv_overrides = usize::from(!lsfg.fp16_acceleration)
            + usize::from(!lsfg.override_present_mode)
            + usize::from(lsfg.preserve_swapchain_image_count);

        let adv_rows = vec![
            self.toggle_row(
                "fg-lsfg-fp16",
                t("settings.framegen.mako.fp16"),
                t("settings.framegen.mako.fp16_help"),
                lsfg.fp16_acceleration,
                |this, on, cx| this.update_lsfg(cx, |s| s.fp16_acceleration = on),
                cx,
            ),
            self.toggle_row(
                "fg-lsfg-present",
                t("settings.framegen.lsfg.override_present"),
                t("settings.framegen.lsfg.override_present_help"),
                lsfg.override_present_mode,
                |this, on, cx| this.update_lsfg(cx, |s| s.override_present_mode = on),
                cx,
            ),
            self.toggle_row(
                "fg-lsfg-swapchain",
                t("settings.framegen.lsfg.preserve_swapchain"),
                t("settings.framegen.lsfg.preserve_swapchain_help"),
                lsfg.preserve_swapchain_image_count,
                |this, on, cx| this.update_lsfg(cx, |s| s.preserve_swapchain_image_count = on),
                cx,
            ),
        ];

        v_flex()
            .w_full()
            .gap_3p5()
            .child(bento_pair(fg_card, color_card))
            .child(self.advanced_disclosure_rows("fg-lsfg-advanced", adv_overrides, adv_rows, cx))
            .into_any_element()
    }

    pub(super) fn render_smooth_motion_card(
        &self,
        graphics_queue: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.section_card(
            None,
            vec![
                div()
                    .w_full()
                    .px_4()
                    .py_3()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("settings.framegen.smooth_motion.desc"))
                    .into_any_element(),
                self.toggle_row(
                    "fg-smooth-gfx-queue",
                    t("settings.framegen.smooth_motion.graphics_queue"),
                    t("settings.framegen.smooth_motion.graphics_queue_help"),
                    graphics_queue,
                    |this, on, cx| this.update_smooth_graphics_queue(on, cx),
                    cx,
                ),
            ],
        )
    }
}
