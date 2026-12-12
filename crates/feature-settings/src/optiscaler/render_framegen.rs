//! Frame generation card (FG Input, FG Output, Streamline spoofing, RDNA 3
//! MLFG Proton env toggle, and Anti-Lag 2 + native FSR FG conflict hint) for
//! [`OptiscalerPanel`].

use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div,
};
use irori_reshade::optiscaler::{FgInput, FgOutput, GpuDriverMode, LowLatencyOutput};
use irori_ui::surface::hairline_color;

use crate::widgets::{SegmentedOption, capsule_choice, capsule_input_shell, label_with_tooltip};

use super::OptiscalerPanel;
use super::render_ready::{opti_mini_select, opti_reset_btn, opti_section_box};

impl OptiscalerPanel {
    pub(super) fn render_framegen_card(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, warning, secondary) = {
            let th = cx.theme();
            (th.muted_foreground, th.warning, th.secondary)
        };
        let border = hairline_color(cx);
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;

        let reset_btn = |id: &'static str,
                         overridden: bool,
                         on_reset: fn(&mut Self, &mut Window, &mut Context<Self>),
                         cx: &mut Context<Self>| {
            opti_reset_btn(id, overridden, busy, on_reset, cx)
        };

        let mini_select = |tip_key: &'static str,
                           label: SharedString,
                           help: SharedString,
                           reset: Option<AnyElement>,
                           control: AnyElement| {
            opti_mini_select(tip_key, label, help, reset, control, muted_fg)
        };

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

        let body = v_flex()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_start()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(mini_select(
                        "opti-fg-input",
                        self.labels.fg_input_label.clone(),
                        self.labels.fg_input_help.clone(),
                        reset_btn(
                            "optiscaler-reset-fg-input",
                            self.config.fg_input != FgInput::Auto,
                            |this, window, cx| {
                                this.config.fg_input = FgInput::Auto;
                                this.config_initialized = true;
                                this.sync_selects(window, cx);
                                cx.notify();
                            },
                            cx,
                        ),
                        capsule_input_shell(cx)
                            .w_full()
                            .child(
                                Select::new(&self.fg_input_select)
                                    .id("optiscaler-fg-input")
                                    .appearance(false)
                                    .accessibility_label(self.labels.fg_input_label.clone())
                                    .disabled(busy)
                                    .w_full(),
                            )
                            .into_any_element(),
                    ))
                    .child(mini_select(
                        "opti-fg-output",
                        self.labels.fg_output_label.clone(),
                        self.labels.fg_output_help.clone(),
                        reset_btn(
                            "optiscaler-reset-fg-output",
                            self.config.fg_output != FgOutput::Auto,
                            |this, window, cx| {
                                this.config.fg_output = FgOutput::Auto;
                                this.config_initialized = true;
                                this.sync_selects(window, cx);
                                cx.notify();
                            },
                            cx,
                        ),
                        capsule_input_shell(cx)
                            .w_full()
                            .child(
                                Select::new(&self.fg_output_select)
                                    .id("optiscaler-fg-output")
                                    .appearance(false)
                                    .accessibility_label(self.labels.fg_output_label.clone())
                                    .disabled(busy)
                                    .w_full(),
                            )
                            .into_any_element(),
                    )),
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
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .child(label_with_tooltip(
                                self.labels.streamline_label.clone(),
                                Some((
                                    SharedString::new_static("opti-streamline"),
                                    self.labels.streamline_help.clone(),
                                )),
                                muted_fg,
                            ))
                            .children(reset_btn(
                                "optiscaler-reset-streamline",
                                self.config.streamline_spoofing.is_some(),
                                |this, _, cx| {
                                    this.config.streamline_spoofing = None;
                                    this.config_initialized = true;
                                    cx.notify();
                                },
                                cx,
                            )),
                    )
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
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(label_with_tooltip(
                                    self.labels.mlfg_label.clone(),
                                    Some((
                                        SharedString::new_static("opti-mlfg-rdna3"),
                                        self.labels.mlfg_help.clone(),
                                    )),
                                    muted_fg,
                                ))
                                .children(reset_btn(
                                    "optiscaler-reset-mlfg-rdna3",
                                    self.config.force_mlfg_rdna3
                                        != self.global_config.force_mlfg_rdna3,
                                    |this, _, cx| {
                                        this.config.force_mlfg_rdna3 =
                                            this.global_config.force_mlfg_rdna3;
                                        this.config_initialized = true;
                                        cx.notify();
                                    },
                                    cx,
                                )),
                        )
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
                        .text_color(warning)
                        .child(self.labels.fg_al2_conflict.clone()),
                )
            });

        opti_section_box(self.labels.card_framegen.clone(), None, body, cx).into_any_element()
    }
}
