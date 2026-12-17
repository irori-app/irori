//! Low latency lane editor (AMD Anti-Lag Vk / Anti-Lag 2, LatencyFlex, XeLL,
//! and NVIDIA Reflex override via `[fakenvapi]`) for [`OptiscalerPanel`].

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString, Styled as _,
};
use irori_reshade::optiscaler::{GpuDriverMode, LowLatencyOutput};
use irori_ui::components::divided_stack;

use crate::widgets::{SegmentedOption, capsule_choice, label_with_tooltip, semantic_pill_tag};

use super::OptiscalerPanel;
use super::labels::host_has_amd_gpu;
use super::render_ready::opti_inline_row;

impl OptiscalerPanel {
    pub(super) fn render_latency_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, primary, secondary) = {
            let th = cx.theme();
            (th.muted_foreground, th.primary, th.secondary)
        };
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let eff_ll = self.config.effective_low_latency();

        let mut rows: Vec<AnyElement> = Vec::with_capacity(3);

        if !is_nvidia {
            let mut entries: Vec<(&'static str, &SharedString, LowLatencyOutput, bool)> = vec![
                (
                    "optiscaler-ll-auto",
                    &self.labels.tri_auto,
                    LowLatencyOutput::Auto,
                    false,
                ),
                (
                    "optiscaler-ll-antilag-vk",
                    &self.labels.ll_antilag_vk,
                    LowLatencyOutput::AntiLagVk,
                    false,
                ),
            ];
            if !cfg!(target_os = "linux") || eff_ll == LowLatencyOutput::AntiLag2 {
                entries.push((
                    "optiscaler-ll-antilag2",
                    &self.labels.ll_antilag2,
                    LowLatencyOutput::AntiLag2,
                    false,
                ));
            }
            entries.push((
                "optiscaler-ll-lfx",
                &self.labels.ll_lfx,
                LowLatencyOutput::LatencyFlex,
                true,
            ));
            entries.push((
                "optiscaler-ll-xell",
                &self.labels.ll_xell,
                LowLatencyOutput::XeLL,
                false,
            ));

            let opts = entries
                .into_iter()
                .map(|(id, label, out, force_lfx)| SegmentedOption {
                    id: ElementId::Name(SharedString::new_static(id)),
                    debug_id: id.into(),
                    label: label.clone(),
                    tooltip: None,
                    selected: eff_ll == out,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.config.low_latency_output = out;
                        this.config.force_latency_flex = force_lfx;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                })
                .collect::<Vec<_>>();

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

            rows.push(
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
                    .into_any_element(),
            );
        }

        if !is_nvidia && eff_ll == LowLatencyOutput::LatencyFlex {
            let lfx_mode_choice = capsule_choice(
                [
                    (
                        "optiscaler-lfx-conservative",
                        &self.labels.lfx_conservative,
                        0u8,
                    ),
                    ("optiscaler-lfx-aggressive", &self.labels.lfx_aggressive, 1),
                    ("optiscaler-lfx-reflex", &self.labels.lfx_reflex_ids, 2),
                ]
                .map(|(id, label, mode)| SegmentedOption {
                    id: ElementId::Name(SharedString::new_static(id)),
                    debug_id: id.into(),
                    label: label.clone(),
                    tooltip: None,
                    selected: self.config.latency_flex_mode == mode,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.config.latency_flex_mode = mode;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                }),
                busy,
                cx,
            );
            rows.push(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .bg(secondary.opacity(0.32))
                    .child(label_with_tooltip(
                        self.labels.lfx_pacing_label.clone(),
                        Some((
                            SharedString::new_static("opti-lfx"),
                            self.labels.lfx_help.clone(),
                        )),
                        muted_fg,
                    ))
                    .child(lfx_mode_choice)
                    .into_any_element(),
            );
        }

        let reflex_choice = capsule_choice(
            [
                ("optiscaler-reflex-auto", &self.labels.reflex_follow, 0u8),
                ("optiscaler-reflex-off", &self.labels.reflex_disable, 1),
                ("optiscaler-reflex-on", &self.labels.reflex_enable, 2),
            ]
            .map(|(id, label, mode)| SegmentedOption {
                id: ElementId::Name(SharedString::new_static(id)),
                debug_id: id.into(),
                label: label.clone(),
                tooltip: None,
                selected: self.config.force_reflex == mode,
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.config.force_reflex = mode;
                    this.config_initialized = true;
                    cx.notify();
                })),
            }),
            busy,
            cx,
        );
        rows.push(opti_inline_row(
            self.labels.reflex_label.clone(),
            "opti-reflex",
            self.labels.reflex_help.clone(),
            reflex_choice,
            cx,
        ));

        divided_stack(rows, cx)
    }
}
