//! Low latency lane editor (AMD Anti-Lag Vk / Anti-Lag 2, LatencyFlex, XeLL,
//! and NVIDIA Reflex override via `[fakenvapi]`) for [`OptiscalerPanel`].

use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
};
use irori_reshade::optiscaler::{GpuDriverMode, LowLatencyOutput};
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone, SettingRow, divided_stack};
use irori_ui::i18n::t;

use irori_ui::settings_widgets::capsule_choice;

use super::OptiscalerPanel;
use super::labels::{host_has_amd_gpu, low_latency_label};
use super::render_ready::{opti_option, opti_row};

impl OptiscalerPanel {
    pub(super) fn render_latency_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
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
                    cx.listener(move |this, _, _, cx| {
                        this.config.low_latency_output = out;
                        this.config.force_latency_flex = force_lfx;
                        this.config_initialized = true;
                        cx.notify();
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

            let mut row = SettingRow::new(
                t("settings.optiscaler.ll.output.label"),
                capsule_choice(opts, busy, cx),
            )
            .tooltip(
                SharedString::new_static("opti-ll-output"),
                t("settings.optiscaler.ll.output.help"),
            )
            .stacked(true);
            row.status = hint.map(|text| Pill::tonal(text, PillTone::Primary).into_any_element());
            rows.push(row.into_any_element());
        }

        if !is_nvidia && eff_ll == LowLatencyOutput::LatencyFlex {
            let lfx_mode_choice = capsule_choice(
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
                cx,
            );
            rows.push(
                div()
                    .w_full()
                    .bg(c.secondary.opacity(0.32))
                    .child(opti_row(
                        t("settings.optiscaler.lfx.pacing_label"),
                        "opti-lfx",
                        t("settings.optiscaler.lfx.help"),
                        true,
                        lfx_mode_choice,
                    ))
                    .into_any_element(),
            );
        }

        let reflex_choice = capsule_choice(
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
            cx,
        );
        rows.push(opti_row(
            t("settings.optiscaler.reflex.label"),
            "opti-reflex",
            t("settings.optiscaler.reflex.help"),
            false,
            reflex_choice,
        ));

        divided_stack(rows, cx)
    }
}
