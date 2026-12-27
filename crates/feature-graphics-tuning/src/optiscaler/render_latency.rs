//! Low latency lane editor (AMD Anti-Lag Vk / Anti-Lag 2, LatencyFlex, XeLL,
//! and NVIDIA Reflex override via `[fakenvapi]`) for [`OptiscalerPanel`].

use super::controls::{picker, row};
use super::render_ready::opti_option;
use super::*;
impl OptiscalerPanel {
    pub(super) fn render_latency_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let eff_ll = self.config.effective_low_latency();

        let mut rows: Vec<AnyElement> = Vec::with_capacity(3);

        if !is_nvidia {
            let mut entries = vec![
                ("optiscaler-ll-auto", LowLatencyOutput::Auto, false),
                (
                    "optiscaler-ll-antilag-vk",
                    LowLatencyOutput::AntiLagVk,
                    false,
                ),
            ];
            if !cfg!(target_os = "linux") || eff_ll == LowLatencyOutput::AntiLag2 {
                entries.push(("optiscaler-ll-antilag2", LowLatencyOutput::AntiLag2, false));
            }
            entries.extend([
                ("optiscaler-ll-lfx", LowLatencyOutput::LatencyFlex, true),
                ("optiscaler-ll-xell", LowLatencyOutput::XeLL, false),
            ]);

            let opts = entries.into_iter().map(|(id, out, force_lfx)| {
                opti_option(
                    id,
                    low_latency_label(out),
                    eff_ll == out,
                    cx.listener(move |this, _, window, cx| {
                        this.edit_fg(
                            |c| {
                                c.low_latency_output = out;
                                c.force_latency_flex = force_lfx;
                            },
                            window,
                            cx,
                        );
                    }),
                )
            });

            let hint: Option<SharedString> = match eff_ll {
                LowLatencyOutput::Auto => {
                    if cfg!(target_os = "linux") {
                        host_has_amd_gpu().then(|| t("settings.optiscaler.ll.hint_auto_vk"))
                    } else {
                        Some(t("settings.optiscaler.ll.hint_auto_al2"))
                    }
                }
                LowLatencyOutput::AntiLagVk => Some(SharedString::new_static("VK_AMD_anti_lag")),
                LowLatencyOutput::AntiLag2 => Some(SharedString::new_static("Anti-Lag 2 SDK")),
                LowLatencyOutput::LatencyFlex | LowLatencyOutput::XeLL => None,
            };

            rows.push(row(
                "opti-ll-output",
                t("settings.optiscaler.ll.output.label"),
                hint,
                t("settings.optiscaler.ll.output.help"),
                picker("optiscaler-ll", opts, busy),
                cx,
            ));
        }

        if !is_nvidia && eff_ll == LowLatencyOutput::LatencyFlex {
            let lfx_mode_choice = picker(
                "optiscaler-lfx",
                [
                    (
                        "optiscaler-lfx-conservative",
                        t("settings.optiscaler.lfx.conservative"),
                        0u8,
                    ),
                    (
                        "optiscaler-lfx-aggressive",
                        t("settings.optiscaler.lfx.aggressive"),
                        1,
                    ),
                    (
                        "optiscaler-lfx-reflex",
                        t("settings.optiscaler.lfx.reflex_ids"),
                        2,
                    ),
                ]
                .map(|(id, label, mode)| {
                    opti_option(
                        id,
                        label,
                        self.config.latency_flex_mode == mode,
                        cx.listener(move |this, _, _, cx| {
                            this.config.latency_flex_mode = mode;
                            this.config_initialized = true;
                            cx.notify();
                        }),
                    )
                }),
                busy,
            );
            rows.push(row(
                "opti-lfx",
                t("settings.optiscaler.lfx.pacing_label"),
                None,
                t("settings.optiscaler.lfx.help"),
                lfx_mode_choice,
                cx,
            ));
        }

        let reflex_choice = picker(
            "optiscaler-reflex",
            [
                (
                    "optiscaler-reflex-auto",
                    t("settings.optiscaler.reflex.follow"),
                    0u8,
                ),
                (
                    "optiscaler-reflex-off",
                    t("settings.optiscaler.reflex.disable"),
                    1,
                ),
                (
                    "optiscaler-reflex-on",
                    t("settings.optiscaler.reflex.enable"),
                    2,
                ),
            ]
            .map(|(id, label, mode)| {
                opti_option(
                    id,
                    label,
                    self.config.force_reflex == mode,
                    cx.listener(move |this, _, _, cx| {
                        this.config.force_reflex = mode;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
        );
        rows.insert(
            usize::from(!is_nvidia),
            row(
                "opti-reflex",
                t("settings.optiscaler.reflex.label"),
                is_nvidia.then(|| t("settings.optiscaler.ll.native_nvapi")),
                t("settings.optiscaler.reflex.help"),
                reflex_choice,
                cx,
            ),
        );
        divided_stack(rows, cx)
    }
}
