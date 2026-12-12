//! LSFG-VK v2 and NVIDIA Smooth Motion configuration cards inside [`FrameGenPanel`].

use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, div};
use irori_core::LsfgSettings;
use irori_ui::i18n::t;

use super::FrameGenPanel;

impl FrameGenPanel {
    pub(super) fn render_lsfg_card(
        &self,
        lsfg: &LsfgSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let main_card = self.section_card(
            None,
            vec![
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
                self.toggle_row(
                    "fg-lsfg-perf",
                    t("settings.framegen.performance_mode"),
                    t("settings.framegen.performance_mode_help"),
                    lsfg.performance_mode,
                    |this, on, cx| this.update_lsfg(cx, |s| s.performance_mode = on),
                    cx,
                ),
            ],
            cx,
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
            .gap_3()
            .child(main_card)
            .child(self.advanced_disclosure_rows("fg-lsfg-advanced", adv_overrides, adv_rows, cx))
            .into_any_element()
    }

    pub(super) fn render_smooth_motion_card(
        &self,
        graphics_queue: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        self.section_card(
            None,
            vec![
                div()
                    .w_full()
                    .px_4()
                    .py_3()
                    .text_xs()
                    .text_color(muted_fg)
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
            cx,
        )
        .into_any_element()
    }
}
