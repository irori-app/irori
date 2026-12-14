//! Frame generation lane editor (cross-tab conflict banner, 1-click FG Input
//! and FG Output chips, Streamline spoofing, RDNA 3 MLFG Proton toggle, and
//! Anti-Lag 2 + native FSR FG conflict hint) for [`OptiscalerPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, div,
};
use irori_reshade::optiscaler::{FgInput, FgOutput, GpuDriverMode, LowLatencyOutput};
use irori_ui::i18n::t_args;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, capsule_choice, label_with_tooltip};

use super::labels::{fg_input_label, fg_output_label};
use super::{OpenFrameGenRequested, OptiscalerPanel};

impl OptiscalerPanel {
    pub(super) fn render_framegen_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, warning, secondary, bg) = {
            let th = cx.theme();
            (th.muted_foreground, th.warning, th.secondary, th.background)
        };
        let border = hairline_color(cx);
        let warn_fg = legible(warning, &[bg, secondary], TEXT_CONTRAST, cx);
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let conflict = self.has_frame_gen_conflict(cx);

        let fg_input_chips = capsule_choice(
            FgInput::ALL.iter().map(|&choice| {
                let id = format!("optiscaler-fg-in-{}", choice.as_ini_value());
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label: fg_input_label(choice, &self.labels),
                    tooltip: None,
                    selected: self.config.fg_input == choice,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.config.fg_input = choice;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                }
            }),
            busy,
            cx,
        );

        let fg_output_chips = capsule_choice(
            FgOutput::ALL.iter().map(|&choice| {
                let id = format!("optiscaler-fg-out-{}", choice.as_ini_value());
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label: fg_output_label(choice, &self.labels),
                    tooltip: None,
                    selected: self.config.fg_output == choice,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.config.fg_output = choice;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                }
            }),
            busy,
            cx,
        );

        let streamline_group = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("optiscaler-streamline-auto".into()),
                    debug_id: "optiscaler-streamline-auto".into(),
                    label: self.labels.tri_auto.clone(),
                    tooltip: None,
                    selected: self.config.streamline_spoofing.is_none(),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.streamline_spoofing = None;
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-streamline-on".into()),
                    debug_id: "optiscaler-streamline-on".into(),
                    label: self.labels.tri_on.clone(),
                    tooltip: None,
                    selected: self.config.streamline_spoofing == Some(true),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.streamline_spoofing = Some(true);
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("optiscaler-streamline-off".into()),
                    debug_id: "optiscaler-streamline-off".into(),
                    label: self.labels.tri_off.clone(),
                    tooltip: None,
                    selected: self.config.streamline_spoofing == Some(false),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.config.streamline_spoofing = Some(false);
                        this.config_initialized = true;
                        cx.notify();
                    })),
                },
            ],
            busy,
            cx,
        );

        let show_mlfg = (cfg!(target_os = "linux") && !is_nvidia) || self.config.force_mlfg_rdna3;
        let show_al2_conflict = !is_nvidia
            && self.config.effective_low_latency() == LowLatencyOutput::AntiLag2
            && (self.config.fg_input == FgInput::FsrFg || self.config.fg_output == FgOutput::FsrFg);

        v_flex()
            .w_full()
            .when_some(conflict, |col, engine| {
                let msg = t_args(
                    "settings.optiscaler.fg_conflict",
                    &[("engine", engine.as_ref())],
                );
                col.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .bg(warning.opacity(0.10))
                        .border_b_1()
                        .border_color(warning.opacity(0.40))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .small()
                                        .flex_shrink_0()
                                        .text_color(warn_fg),
                                )
                                .child(div().min_w_0().text_xs().font_medium().child(msg)),
                        )
                        .child(
                            Button::new("optiscaler-open-frame-gen")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::ArrowRight)
                                .label(self.labels.open_frame_gen.clone())
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(OpenFrameGenRequested);
                                })),
                        ),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .child(label_with_tooltip(
                        self.labels.fg_input_label.clone(),
                        Some((
                            SharedString::new_static("opti-fg-input"),
                            self.labels.fg_input_help.clone(),
                        )),
                        muted_fg,
                    ))
                    .child(fg_input_chips),
            )
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(border)
                    .child(label_with_tooltip(
                        self.labels.fg_output_label.clone(),
                        Some((
                            SharedString::new_static("opti-fg-output"),
                            self.labels.fg_output_help.clone(),
                        )),
                        muted_fg,
                    ))
                    .child(fg_output_chips),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(border)
                    .child(label_with_tooltip(
                        self.labels.streamline_label.clone(),
                        Some((
                            SharedString::new_static("opti-streamline"),
                            self.labels.streamline_help.clone(),
                        )),
                        muted_fg,
                    ))
                    .child(div().flex_shrink_0().child(streamline_group)),
            )
            .when(show_mlfg, |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(border)
                        .child(label_with_tooltip(
                            self.labels.mlfg_label.clone(),
                            Some((
                                SharedString::new_static("opti-mlfg-rdna3"),
                                self.labels.mlfg_help.clone(),
                            )),
                            muted_fg,
                        ))
                        .child(
                            div().flex_shrink_0().child(
                                Switch::new("optiscaler-force-mlfg-rdna3")
                                    .checked(self.config.force_mlfg_rdna3)
                                    .disabled(busy)
                                    .accessibility_label(self.labels.mlfg_label.clone())
                                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                                        this.config.force_mlfg_rdna3 = *on;
                                        this.config_initialized = true;
                                        cx.notify();
                                    })),
                            ),
                        ),
                )
            })
            .when(show_al2_conflict, |col| {
                col.child(
                    div()
                        .w_full()
                        .px_4()
                        .py_2p5()
                        .bg(secondary.opacity(0.32))
                        .border_t_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(warn_fg)
                        .child(self.labels.fg_al2_conflict.clone()),
                )
            })
            .into_any_element()
    }
}
