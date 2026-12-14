//! Low latency lane editor (AMD Anti-Lag Vk / Anti-Lag 2, LatencyFlex, XeLL,
//! and NVIDIA Reflex override via `[fakenvapi]`) for [`OptiscalerPanel`].

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_reshade::optiscaler::{GpuDriverMode, LowLatencyOutput};
use irori_ui::surface::hairline_color;

use crate::widgets::{SegmentedOption, capsule_choice, label_with_tooltip, semantic_pill_tag};

use super::OptiscalerPanel;
use super::labels::host_has_amd_gpu;

impl OptiscalerPanel {
    pub(super) fn render_latency_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, primary, secondary) = {
            let th = cx.theme();
            (th.muted_foreground, th.primary, th.secondary)
        };
        let border = hairline_color(cx);
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let eff_ll = self.config.effective_low_latency();

        let ll_section = (!is_nvidia).then(|| {
            let mut opts: Vec<SegmentedOption> = vec![
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-ll-auto")),
                    debug_id: "optiscaler-ll-auto".into(),
                    label: self.labels.tri_auto.clone(),
                    tooltip: None,
                    selected: eff_ll == LowLatencyOutput::Auto,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.low_latency_output = LowLatencyOutput::Auto;
                        this.config.force_latency_flex = false;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-ll-antilag-vk")),
                    debug_id: "optiscaler-ll-antilag-vk".into(),
                    label: self.labels.ll_antilag_vk.clone(),
                    tooltip: None,
                    selected: eff_ll == LowLatencyOutput::AntiLagVk,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.low_latency_output = LowLatencyOutput::AntiLagVk;
                        this.config.force_latency_flex = false;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
            ];
            if !cfg!(target_os = "linux") || eff_ll == LowLatencyOutput::AntiLag2 {
                opts.push(SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-ll-antilag2")),
                    debug_id: "optiscaler-ll-antilag2".into(),
                    label: self.labels.ll_antilag2.clone(),
                    tooltip: None,
                    selected: eff_ll == LowLatencyOutput::AntiLag2,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.low_latency_output = LowLatencyOutput::AntiLag2;
                        this.config.force_latency_flex = false;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                });
            }
            opts.push(SegmentedOption {
                id: ElementId::Name(SharedString::new_static("optiscaler-ll-lfx")),
                debug_id: "optiscaler-ll-lfx".into(),
                label: self.labels.ll_lfx.clone(),
                tooltip: None,
                selected: eff_ll == LowLatencyOutput::LatencyFlex,
                on_click: Box::new(cx.listener(|this, _, _, cx| {
                    this.config.low_latency_output = LowLatencyOutput::LatencyFlex;
                    this.config.force_latency_flex = true;
                    this.config_initialized = true;
                    cx.notify();
                })),
            });
            opts.push(SegmentedOption {
                id: ElementId::Name(SharedString::new_static("optiscaler-ll-xell")),
                debug_id: "optiscaler-ll-xell".into(),
                label: self.labels.ll_xell.clone(),
                tooltip: None,
                selected: eff_ll == LowLatencyOutput::XeLL,
                on_click: Box::new(cx.listener(|this, _, _, cx| {
                    this.config.low_latency_output = LowLatencyOutput::XeLL;
                    this.config.force_latency_flex = false;
                    this.config_initialized = true;
                    cx.notify();
                })),
            });

            let hint: Option<SharedString> = match eff_ll {
                LowLatencyOutput::Auto => {
                    if cfg!(target_os = "linux") {
                        host_has_amd_gpu().then(|| self.labels.ll_hint_auto_vk.clone())
                    } else {
                        Some(self.labels.ll_hint_auto_al2.clone())
                    }
                }
                LowLatencyOutput::AntiLagVk => Some(SharedString::new_static("VK_AMD_anti_lag")),
                LowLatencyOutput::AntiLag2 => Some(SharedString::new_static("Anti-Lag 2 SDK")),
                LowLatencyOutput::LatencyFlex | LowLatencyOutput::XeLL => None,
            };

            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(label_with_tooltip(
                            self.labels.ll_output_label.clone(),
                            Some((
                                SharedString::new_static("opti-ll-output"),
                                self.labels.ll_output_help.clone(),
                            )),
                            muted_fg,
                        ))
                        .when_some(hint, |r, text| {
                            r.child(semantic_pill_tag(text, primary, cx))
                        }),
                )
                .child(capsule_choice(opts, busy, cx))
        });

        let reflex_choice = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("optiscaler-reflex-auto")),
                    debug_id: "optiscaler-reflex-auto".into(),
                    label: self.labels.reflex_follow.clone(),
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
                    label: self.labels.reflex_disable.clone(),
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
                    label: self.labels.reflex_enable.clone(),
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

        let reflex_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .when(!is_nvidia, |r| r.border_t_1().border_color(border))
            .child(label_with_tooltip(
                self.labels.reflex_label.clone(),
                Some((
                    SharedString::new_static("opti-reflex"),
                    self.labels.reflex_help.clone(),
                )),
                muted_fg,
            ))
            .child(div().flex_shrink_0().child(reflex_choice));

        let show_lfx = !is_nvidia && eff_ll == LowLatencyOutput::LatencyFlex;
        let lfx_row = show_lfx.then(|| {
            let lfx_mode_choice = capsule_choice(
                [
                    SegmentedOption {
                        id: ElementId::Name(SharedString::new_static(
                            "optiscaler-lfx-conservative",
                        )),
                        debug_id: "optiscaler-lfx-conservative".into(),
                        label: self.labels.lfx_conservative.clone(),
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
                        label: self.labels.lfx_aggressive.clone(),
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
                        label: self.labels.lfx_reflex_ids.clone(),
                        tooltip: None,
                        selected: self.config.latency_flex_mode == 2,
                        on_click: Box::new(cx.listener(|this, _, _, cx| {
                            this.config.latency_flex_mode = 2;
                            this.config_initialized = true;
                            cx.notify();
                        })),
                    },
                ],
                busy,
                cx,
            );
            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .bg(secondary.opacity(0.32))
                .border_t_1()
                .border_color(border)
                .child(label_with_tooltip(
                    self.labels.lfx_pacing_label.clone(),
                    Some((
                        SharedString::new_static("opti-lfx"),
                        self.labels.lfx_help.clone(),
                    )),
                    muted_fg,
                ))
                .child(lfx_mode_choice)
        });

        v_flex()
            .w_full()
            .children(ll_section)
            .children(lfx_row)
            .child(reflex_row)
            .into_any_element()
    }
}
