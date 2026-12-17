//! Frame generation lane editor (cross-tab conflict banner, 1-click FG Input
//! and FG Output chips, Streamline spoofing, RDNA 3 MLFG Proton toggle, and
//! Anti-Lag 2 + native FSR FG conflict hint) for [`OptiscalerPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Size, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, div};
use irori_reshade::optiscaler::{FgInput, FgOutput, GpuDriverMode, LowLatencyOutput};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, PillTone, divided_stack, status_banner};
use irori_ui::i18n::{t, t_args};

use crate::widgets::capsule_choice;

use super::labels::{fg_input_label, fg_output_display};
use super::render_ready::{opti_option, opti_row};
use super::{OpenFrameGenRequested, OptiscalerPanel};

impl OptiscalerPanel {
    pub(super) fn render_framegen_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let conflict = self.has_frame_gen_conflict(cx);

        let fg_input_chips = capsule_choice(
            FgInput::ALL.iter().map(|&choice| {
                opti_option(
                    format!("optiscaler-fg-in-{}", choice.as_ini_value()),
                    fg_input_label(choice),
                    self.config.fg_input == choice,
                    cx.listener(move |this, _, _, cx| {
                        this.config.fg_input = choice;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
            cx,
        );

        let fg_output_chips = capsule_choice(
            FgOutput::ALL.iter().map(|&choice| {
                opti_option(
                    format!("optiscaler-fg-out-{}", choice.as_ini_value()),
                    fg_output_display(choice),
                    self.config.fg_output == choice,
                    cx.listener(move |this, _, _, cx| {
                        this.config.fg_output = choice;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
            cx,
        );

        let streamline_group = capsule_choice(
            [
                (
                    "optiscaler-streamline-auto",
                    t("settings.optiscaler.tri.auto"),
                    None,
                ),
                (
                    "optiscaler-streamline-on",
                    t("settings.optiscaler.tri.on"),
                    Some(true),
                ),
                (
                    "optiscaler-streamline-off",
                    t("settings.optiscaler.tri.off"),
                    Some(false),
                ),
            ]
            .map(|(id, label, val)| {
                opti_option(
                    id,
                    label,
                    self.config.streamline_spoofing == val,
                    cx.listener(move |this, _, _, cx| {
                        this.config.streamline_spoofing = val;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
            cx,
        );

        let show_mlfg = (cfg!(target_os = "linux") && !is_nvidia) || self.config.force_mlfg_rdna3;
        let show_al2_conflict = !is_nvidia
            && self.config.effective_low_latency() == LowLatencyOutput::AntiLag2
            && (self.config.fg_input == FgInput::FsrFg || self.config.fg_output == FgOutput::FsrFg);

        let mut rows = vec![
            opti_row(
                t("settings.optiscaler.fg_input.label"),
                "opti-fg-input",
                t("settings.optiscaler.fg_input.help"),
                true,
                fg_input_chips,
            ),
            opti_row(
                t("settings.optiscaler.fg_output.label"),
                "opti-fg-output",
                t("settings.optiscaler.fg_output.help"),
                true,
                fg_output_chips,
            ),
            opti_row(
                t("settings.optiscaler.streamline.label"),
                "opti-streamline",
                t("settings.optiscaler.streamline.help"),
                false,
                streamline_group,
            ),
        ];
        if show_mlfg {
            let mlfg_label = t("settings.optiscaler.mlfg_rdna3.label");
            rows.push(opti_row(
                mlfg_label.clone(),
                "opti-mlfg-rdna3",
                t("settings.optiscaler.mlfg_rdna3.help"),
                false,
                Switch::new("optiscaler-force-mlfg-rdna3")
                    .checked(self.config.force_mlfg_rdna3)
                    .disabled(busy)
                    .accessibility_label(mlfg_label)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.config.force_mlfg_rdna3 = *on;
                        this.config_initialized = true;
                        cx.notify();
                    }))
                    .into_any_element(),
            ));
        }
        if show_al2_conflict {
            rows.push(
                div()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .bg(c.secondary.opacity(0.32))
                    .text_xs()
                    .text_color(c.warn_fg)
                    .child(t("settings.optiscaler.fg_al2_conflict"))
                    .into_any_element(),
            );
        }

        v_flex()
            .w_full()
            .when_some(conflict, |col, engine| {
                let msg = t_args(
                    "settings.optiscaler.fg_conflict",
                    &[("engine", engine.as_ref())],
                );
                let mut open_fg = CapsuleBtn::outline(
                    "optiscaler-open-frame-gen",
                    t("settings.optiscaler.open_frame_gen"),
                );
                open_fg.size = Size::XSmall;
                open_fg.icon = Some(IconName::ArrowRight);
                open_fg.on_click = Some(Box::new(cx.listener(|_, _, _, cx| {
                    cx.emit(OpenFrameGenRequested);
                })));
                col.child(
                    div()
                        .w_full()
                        .p_3()
                        .border_b_1()
                        .border_color(c.hairline)
                        .child(status_banner(
                            "optiscaler-fg-conflict-banner".into(),
                            IconName::TriangleAlert,
                            PillTone::Warning,
                            msg,
                            Some(open_fg.into_any_element()),
                            cx,
                        )),
                )
            })
            .child(divided_stack(rows, cx))
            .into_any_element()
    }
}
