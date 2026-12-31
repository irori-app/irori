//! MAKO Renderer v2 configuration cards inside [`FrameGenPanel`]: balanced
//! 2-column Bento (`Frame generation` + `Scaling & display`) and collapsible
//! `Advanced` compatibility & pacing disclosure.

use gpui_kit::{AnyElement, Context, ElementId, IntoElement as _, SharedString};
use irori_settings_schema::LsfgSettings;
use irori_ui::components::SettingRow;
use irori_ui::i18n::t;

use super::{FrameGenPanel, bento_pair};
use irori_ui::settings_widgets::{SegmentedOption, capsule_choice};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MakoQuality {
    Quality,
    Balanced,
    Performance,
    ExtraPerformance,
    Ultra,
}

impl MakoQuality {
    fn from_settings(lsfg: &LsfgSettings) -> Self {
        if lsfg.ultra_performance {
            return Self::Ultra;
        }
        match lsfg.fg_mode.trim().to_ascii_lowercase().as_str() {
            "quality" => Self::Quality,
            "performance" => Self::Performance,
            "extra-performance" => Self::ExtraPerformance,
            "balanced" => Self::Balanced,
            _ if lsfg.performance_mode => Self::Performance,
            _ => Self::Balanced,
        }
    }

    fn apply(self, s: &mut LsfgSettings) {
        s.ultra_performance = self == Self::Ultra;
        s.performance_mode = matches!(
            self,
            Self::Performance | Self::ExtraPerformance | Self::Ultra
        );
        s.fg_mode = match self {
            Self::Quality => "quality".into(),
            Self::Performance => "performance".into(),
            Self::ExtraPerformance => "extra-performance".into(),
            Self::Balanced | Self::Ultra => String::new(),
        };
    }
}

impl FrameGenPanel {
    pub(super) fn render_mako_cards(
        &self,
        lsfg: &LsfgSettings,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement, AnyElement) {
        let off_label = t("settings.framegen.method.none");

        // --- Left Bento Column: Frame Generation ---
        let mode_row = SettingRow::new(
            t("settings.framegen.mako.mode"),
            capsule_choice(
                [
                    (
                        "fg-mako-fixed",
                        t("settings.framegen.mako.mode_fixed"),
                        false,
                    ),
                    (
                        "fg-mako-adaptive",
                        t("settings.framegen.mako.mode_adaptive"),
                        true,
                    ),
                ]
                .map(|(id, label, adaptive)| SegmentedOption {
                    id: ElementId::Name(SharedString::new_static(id)),
                    debug_id: id.into(),
                    label,
                    tooltip: None,
                    selected: lsfg.adaptive_mode == adaptive,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.update_lsfg(cx, |s| s.adaptive_mode = adaptive);
                    })),
                }),
                false,
                cx,
            ),
        )
        .tooltip(
            SharedString::new_static("fg-mako-mode"),
            t("settings.framegen.mako.mode_help"),
        )
        .into_any_element();

        let mut fg_rows: Vec<AnyElement> = vec![mode_row];
        if !lsfg.adaptive_mode {
            fg_rows.push(Self::chip_row(
                "mako-mult",
                t("settings.framegen.multiplier"),
                Some(t("settings.framegen.multiplier_help")),
                &[
                    ("2×".into(), 2u8),
                    ("3×".into(), 3),
                    ("4×".into(), 4),
                    ("5×".into(), 5),
                ],
                lsfg.multiplier.clamp(2, 5),
                |this, v, cx| this.update_lsfg(cx, |s| s.multiplier = v),
                cx,
            ));
        } else {
            let (target_label, target_help) = if lsfg.adaptive_target_refresh_rate {
                (
                    t("settings.framegen.mako.fallback_target_fps"),
                    t("settings.framegen.mako.fallback_target_fps_help"),
                )
            } else {
                (
                    t("settings.framegen.mako.target_fps"),
                    t("settings.framegen.mako.target_fps_help"),
                )
            };
            fg_rows.extend([
                self.toggle_row(
                    "fg-mako-match-refresh",
                    t("settings.framegen.mako.match_refresh"),
                    t("settings.framegen.mako.match_refresh_help"),
                    lsfg.adaptive_target_refresh_rate,
                    |this, on, cx| this.update_lsfg(cx, |s| s.adaptive_target_refresh_rate = on),
                    cx,
                ),
                Self::chip_row(
                    "mako-target-fps",
                    target_label,
                    Some(target_help),
                    &[
                        ("60".into(), 60u16),
                        ("90".into(), 90),
                        ("120".into(), 120),
                        ("144".into(), 144),
                        ("165".into(), 165),
                        ("240".into(), 240),
                    ],
                    lsfg.target_fps,
                    |this, v, cx| this.update_lsfg(cx, |s| s.target_fps = v),
                    cx,
                ),
                Self::chip_row(
                    "mako-max-mult",
                    t("settings.framegen.mako.max_multiplier"),
                    Some(t("settings.framegen.mako.max_multiplier_help")),
                    &[
                        ("2×".into(), 2u8),
                        ("3×".into(), 3),
                        ("4×".into(), 4),
                        ("5×".into(), 5),
                    ],
                    lsfg.adaptive_max_multiplier.clamp(2, 5),
                    |this, v, cx| this.update_lsfg(cx, |s| s.adaptive_max_multiplier = v),
                    cx,
                ),
                self.toggle_row(
                    "fg-mako-steady-cap",
                    t("settings.framegen.mako.steady_base_cap"),
                    t("settings.framegen.mako.steady_base_cap_help"),
                    lsfg.adaptive_auto_base_fps_cap,
                    |this, on, cx| this.update_lsfg(cx, |s| s.adaptive_auto_base_fps_cap = on),
                    cx,
                ),
            ]);
        }
        fg_rows.extend([
            Self::chip_row(
                "mako-flow",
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
            Self::chip_row(
                "mako-quality",
                t("settings.framegen.mako.quality_mode"),
                Some(t("settings.framegen.mako.quality_mode_help")),
                &[
                    (
                        t("settings.framegen.afmf.mode_quality"),
                        MakoQuality::Quality,
                    ),
                    (
                        t("settings.framegen.mako.mode_balanced"),
                        MakoQuality::Balanced,
                    ),
                    (
                        t("settings.framegen.afmf.mode_performance"),
                        MakoQuality::Performance,
                    ),
                    (
                        t("settings.framegen.mako.mode_extra_perf"),
                        MakoQuality::ExtraPerformance,
                    ),
                    (t("settings.framegen.mako.ultra_perf"), MakoQuality::Ultra),
                ],
                MakoQuality::from_settings(lsfg),
                |this, mode, cx| this.update_lsfg(cx, |s| mode.apply(s)),
                cx,
            ),
        ]);
        let fg_card = self.section_card(Some(t("settings.framegen.card.generation")), fg_rows);

        // --- Right Bento Column: Scaling & display ---
        let scaling_method = match lsfg.scaling_method.trim().to_ascii_lowercase().as_str() {
            "mako" => "mako",
            "ls1" => "ls1",
            "ls1-performance" => "ls1-performance",
            "native" => "native",
            _ => "",
        };
        let overlay_style = match lsfg.overlay_style.trim().to_ascii_lowercase().as_str() {
            "bar" => "bar",
            "rectangle" => "rectangle",
            "fps-only" => "fps-only",
            _ => "",
        };
        let hdr_quality = match lsfg.hdr_quality.trim().to_ascii_lowercase().as_str() {
            "quality" => "quality",
            "balanced" => "balanced",
            _ => "",
        };

        let mut display_rows: Vec<AnyElement> = vec![Self::chip_row(
            "mako-scale",
            t("settings.framegen.mako.spatial_scaling"),
            Some(t("settings.framegen.mako.spatial_scaling_help")),
            &[
                (off_label.clone(), ""),
                (SharedString::new_static("MAKO"), "mako"),
                (SharedString::new_static("LS1"), "ls1"),
                (SharedString::new_static("LS1 Perf"), "ls1-performance"),
                (SharedString::new_static("Native"), "native"),
            ],
            scaling_method,
            |this, v, cx| this.update_lsfg(cx, |s| s.scaling_method = v.into()),
            cx,
        )];
        if !scaling_method.is_empty() {
            if scaling_method != "native" {
                display_rows.push(Self::chip_row(
                    "mako-scale-factor",
                    t("settings.framegen.mako.scaling_factor"),
                    Some(t("settings.framegen.mako.scaling_factor_help")),
                    &[
                        ("1.25×".into(), 125u16),
                        ("1.50×".into(), 150),
                        ("1.75×".into(), 175),
                        ("2.00×".into(), 200),
                    ],
                    lsfg.scaling_factor.clamp(100, 200),
                    |this, v, cx| this.update_lsfg(cx, |s| s.scaling_factor = v),
                    cx,
                ));
            }
            display_rows.push(Self::chip_row(
                "mako-scale-sharp",
                t("settings.framegen.mako.sharpness"),
                Some(t("settings.framegen.mako.sharpness_help")),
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
            ));
            if scaling_method != "native" {
                display_rows.push(self.toggle_row(
                    "fg-mako-supersampling",
                    t("settings.framegen.mako.supersampling"),
                    t("settings.framegen.mako.supersampling_help"),
                    lsfg.scaling_supersampling,
                    |this, on, cx| this.update_lsfg(cx, |s| s.scaling_supersampling = on),
                    cx,
                ));
            }
        }
        display_rows.extend([
            Self::chip_row(
                "mako-overlay",
                t("settings.framegen.mako.overlay"),
                Some(t("settings.framegen.mako.overlay_help")),
                &[
                    (off_label.clone(), ""),
                    (t("settings.framegen.mako.overlay_bar"), "bar"),
                    (t("settings.framegen.mako.overlay_panel"), "rectangle"),
                    (SharedString::new_static("FPS"), "fps-only"),
                ],
                overlay_style,
                |this, v, cx| this.update_lsfg(cx, |s| s.overlay_style = v.into()),
                cx,
            ),
            Self::chip_row(
                "mako-hdr",
                t("settings.framegen.mako.hdr_quality"),
                Some(t("settings.framegen.mako.hdr_quality_help")),
                &[
                    (t("settings.framegen.afmf.mode_quality"), "quality"),
                    (t("settings.framegen.mako.mode_balanced"), "balanced"),
                    (t("settings.framegen.afmf.mode_performance"), ""),
                ],
                hdr_quality,
                |this, v, cx| this.update_lsfg(cx, |s| s.hdr_quality = v.into()),
                cx,
            ),
        ]);
        let display_card =
            self.section_card(Some(t("settings.framegen.mako.card.display")), display_rows);

        // --- Advanced Disclosure (2-column Bento) ---
        let adv_left = self.mako_pacing(lsfg, cx);

        let mut compat_rows: Vec<AnyElement> = vec![
            self.toggle_row(
                "fg-mako-fp16",
                t("settings.framegen.mako.fp16"),
                t("settings.framegen.mako.fp16_help"),
                lsfg.fp16_acceleration,
                |this, on, cx| this.update_lsfg(cx, |s| s.fp16_acceleration = on),
                cx,
            ),
            self.toggle_row(
                "fg-mako-swapchain",
                t("settings.framegen.lsfg.preserve_swapchain"),
                t("settings.framegen.lsfg.preserve_swapchain_help"),
                lsfg.preserve_swapchain_image_count,
                |this, on, cx| this.update_lsfg(cx, |s| s.preserve_swapchain_image_count = on),
                cx,
            ),
            self.toggle_row(
                "fg-mako-mailbox",
                t("settings.framegen.mako.mailbox_compat"),
                t("settings.framegen.mako.mailbox_compat_help"),
                lsfg.mailbox_presentation_compat,
                |this, on, cx| this.update_lsfg(cx, |s| s.mailbox_presentation_compat = on),
                cx,
            ),
        ];

        // Show Target GPU selector only on multi-GPU hosts or if already overridden.
        if let Some(adapters) = self.graphics().map(|g| &g.adapters)
            && (adapters.len() > 1 || !lsfg.target_gpu.trim().is_empty())
        {
            let current_gpu = lsfg.target_gpu.trim().to_string();
            let mut gpu_opts: Vec<SegmentedOption> = vec![SegmentedOption {
                id: ElementId::Name(SharedString::new_static("fg-mako-gpu-auto")),
                debug_id: "fg-mako-gpu-auto".into(),
                label: t("settings.framegen.afmf.auto"),
                tooltip: None,
                selected: current_gpu.is_empty(),
                on_click: Box::new(cx.listener(|this, _, _, cx| {
                    this.update_lsfg(cx, |s| s.target_gpu.clear());
                })),
            }];
            for (ix, card) in adapters.iter().enumerate() {
                let slot = card.slot.clone();
                let id = format!("fg-mako-gpu-{ix}");
                gpu_opts.push(SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label: card.name().into(),
                    tooltip: Some(card.slot.clone().into()),
                    selected: current_gpu == slot,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        let target = slot.clone();
                        this.update_lsfg(cx, |s| s.target_gpu = target);
                    })),
                });
            }
            compat_rows.push(
                SettingRow::new(
                    t("settings.framegen.mako.target_gpu"),
                    capsule_choice(gpu_opts, false, cx),
                )
                .tooltip(
                    SharedString::new_static("fg-mako-target-gpu"),
                    t("settings.framegen.mako.target_gpu_help"),
                )
                .stacked(true)
                .into_any_element(),
            );
        }

        let adv_right =
            self.section_column(t("settings.framegen.mako.card.compat"), compat_rows, cx);
        let adv_overrides = [
            lsfg.fg_model
                .trim()
                .eq_ignore_ascii_case("lossless-scaling"),
            lsfg.gpu_headroom_percent > 0,
            lsfg.dynamic_cadence_recovery,
            lsfg.base_fps_cap > 0,
            lsfg.refresh_threshold > 0,
            !lsfg.fp16_acceleration,
            lsfg.preserve_swapchain_image_count,
            lsfg.mailbox_presentation_compat,
            !lsfg.target_gpu.trim().is_empty(),
        ]
        .into_iter()
        .filter(|&b| b)
        .count();

        (
            fg_card,
            display_card,
            self.advanced_disclosure(
                "fg-mako-advanced",
                adv_overrides,
                bento_pair(adv_left, adv_right).into_any_element(),
                cx,
            ),
        )
    }
}

impl FrameGenPanel {
    fn mako_pacing(&self, lsfg: &LsfgSettings, cx: &mut Context<Self>) -> gpui_kit::Div {
        let off_label = t("settings.framegen.method.none");
        let fg_model = if lsfg
            .fg_model
            .trim()
            .eq_ignore_ascii_case("lossless-scaling")
        {
            "lossless-scaling"
        } else {
            ""
        };
        let mut pacing_rows: Vec<AnyElement> = vec![Self::chip_row(
            "mako-model",
            t("settings.framegen.mako.fg_model"),
            Some(t("settings.framegen.mako.fg_model_help")),
            &[
                (SharedString::new_static("MAKO FG"), ""),
                (
                    SharedString::new_static("Lossless Scaling"),
                    "lossless-scaling",
                ),
            ],
            fg_model,
            |this, v, cx| this.update_lsfg(cx, |s| s.fg_model = v.into()),
            cx,
        )];
        if self.has_amd_gpu() || lsfg.gpu_headroom_percent > 0 {
            pacing_rows.push(Self::chip_row(
                "mako-headroom",
                t("settings.framegen.mako.gpu_headroom"),
                Some(t("settings.framegen.mako.gpu_headroom_help")),
                &[
                    (off_label.clone(), 0u8),
                    ("5%".into(), 5),
                    ("10%".into(), 10),
                    ("15%".into(), 15),
                    ("20%".into(), 20),
                ],
                lsfg.gpu_headroom_percent,
                |this, v, cx| {
                    this.update_lsfg(cx, |s| {
                        s.gpu_headroom_percent = v;
                        if v > 0 {
                            s.dynamic_cadence_recovery = false;
                        }
                    })
                },
                cx,
            ));
        }
        if lsfg.gpu_headroom_percent > 0 || lsfg.dynamic_cadence_recovery {
            let key = if lsfg.dynamic_cadence_recovery {
                "settings.framegen.mako.dynamic_recovery_help"
            } else {
                "settings.framegen.mako.gpu_headroom_help"
            };
            pacing_rows.push(irori_ui::settings_widgets::muted(t(key), cx).into_any_element());
        }
        pacing_rows.extend([
            self.toggle_row(
                "fg-mako-recovery",
                t("settings.framegen.mako.dynamic_recovery"),
                t("settings.framegen.mako.dynamic_recovery_help"),
                lsfg.dynamic_cadence_recovery,
                |this, on, cx| {
                    this.update_lsfg(cx, |s| {
                        s.dynamic_cadence_recovery = on;
                        if on {
                            s.gpu_headroom_percent = 0;
                        }
                    })
                },
                cx,
            ),
            Self::chip_row(
                "mako-base-cap",
                t("settings.framegen.mako.base_fps_cap"),
                Some(t("settings.framegen.mako.base_fps_cap_help")),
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
            ),
            Self::chip_row(
                "mako-refresh",
                t("settings.framegen.mako.refresh_threshold"),
                Some(t("settings.framegen.mako.refresh_threshold_help")),
                &[
                    (off_label, 0u16),
                    ("60 Hz".into(), 60),
                    ("90 Hz".into(), 90),
                    ("120 Hz".into(), 120),
                    ("144 Hz".into(), 144),
                ],
                lsfg.refresh_threshold,
                |this, v, cx| this.update_lsfg(cx, |s| s.refresh_threshold = v),
                cx,
            ),
        ]);

        self.section_column(t("settings.framegen.mako.card.pacing"), pacing_rows, cx)
    }
}
