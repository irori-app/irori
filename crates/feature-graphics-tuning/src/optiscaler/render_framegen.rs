//! Frame generation lane editor (cross-tab conflict banner, ANR FG custom
//! DLSS-G provider controls, 1-click FG Input and FG Output chips, Streamline
//! spoofing, RDNA 3 MLFG Proton toggle, and Anti-Lag 2 + native FSR FG
//! conflict hint) for [`OptiscalerPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
};
use irori_reshade::optiscaler::{
    FgInput, FgOutput, GpuDriverMode, LowLatencyOutput, OptiscalerChannel,
};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, Pill, PillTone, SettingRow, divided_stack, status_banner};
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::capsule_choice;

use super::labels::{fg_input_label, fg_output_display};
use super::render_ready::{opti_option, opti_row};
use super::{ANR_FG_WEBSITE_URL, OpenFrameGenRequested, OptiscalerPanel};

impl OptiscalerPanel {
    pub(super) fn render_framegen_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let conflict = self.has_frame_gen_conflict(cx);
        let anr_supported = !cfg!(target_os = "macos");
        let anr_on = anr_supported && self.config.enable_anr_fg;
        let anr_needs_nightly = anr_on && self.config.channel != OptiscalerChannel::Nightly;
        let manual_fg_disabled = busy || anr_on;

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
            manual_fg_disabled,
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
            manual_fg_disabled,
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
            && !anr_on
            && self.config.effective_low_latency() == LowLatencyOutput::AntiLag2
            && (self.config.fg_input == FgInput::FsrFg || self.config.fg_output == FgOutput::FsrFg);

        let mut rows: Vec<AnyElement> = Vec::with_capacity(8);

        if anr_supported {
            self.push_anr_fg_rows(&mut rows, anr_on, busy, cx);
        }

        rows.push(opti_row(
            t("settings.optiscaler.fg_input.label"),
            "opti-fg-input",
            t("settings.optiscaler.fg_input.help"),
            true,
            fg_input_chips,
        ));
        rows.push(opti_row(
            t("settings.optiscaler.fg_output.label"),
            "opti-fg-output",
            t("settings.optiscaler.fg_output.help"),
            true,
            fg_output_chips,
        ));
        rows.push(opti_row(
            t("settings.optiscaler.streamline.label"),
            "opti-streamline",
            t("settings.optiscaler.streamline.help"),
            false,
            streamline_group,
        ));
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
                col.child(self.render_fg_conflict_banner(engine, cx))
            })
            .when(anr_needs_nightly, |col| {
                col.child(self.render_anr_nightly_banner(busy, cx))
            })
            .child(divided_stack(rows, cx))
            .into_any_element()
    }

    fn push_anr_fg_rows(
        &self,
        rows: &mut Vec<AnyElement>,
        anr_on: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) {
        let anr_label = t("settings.optiscaler.anr_fg.label");
        let mut anr_link = CapsuleBtn::icon_only(
            "optiscaler-anr-fg-website",
            IconName::ExternalLink,
            t("settings.optiscaler.anr_fg.website"),
        );
        anr_link.size = Size::XSmall;
        anr_link.compact = false;
        anr_link.on_click = Some(Box::new(|_, _, cx| {
            cx.open_url(ANR_FG_WEBSITE_URL);
        }));

        let mut anr_row = SettingRow::new(
            anr_label.clone(),
            Switch::new("optiscaler-anr-fg")
                .checked(self.config.enable_anr_fg)
                .disabled(busy)
                .accessibility_label(anr_label)
                .on_change(cx.listener(|this, on: &bool, window, cx| {
                    this.config.enable_anr_fg = *on;
                    this.config_initialized = true;
                    if *on {
                        this.config.fg_input = FgInput::NvngxFg;
                        this.config.fg_output = FgOutput::Auto;
                        if this.config.channel != OptiscalerChannel::Nightly {
                            this.set_channel(OptiscalerChannel::Nightly, window, cx);
                            return;
                        }
                    } else if this.config.fg_input == FgInput::NvngxFg {
                        this.config.fg_input = FgInput::Auto;
                    }
                    cx.notify();
                }))
                .into_any_element(),
        )
        .tooltip(
            SharedString::new_static("opti-anr-fg"),
            t("settings.optiscaler.anr_fg.help"),
        );
        anr_row.status = Some(
            h_flex()
                .items_center()
                .gap_1p5()
                .when(anr_on, |row| {
                    row.when_some(self.config.anr_fg_version.as_deref(), |r, ver| {
                        r.child(Pill::neutral(ver.to_string().into()))
                    })
                })
                .child(anr_link)
                .into_any_element(),
        );
        rows.push(anr_row.into_any_element());

        if !anr_on {
            return;
        }

        let max_gen_chips = capsule_choice(
            [
                (
                    "optiscaler-anr-max-auto",
                    t("settings.optiscaler.anr_fg.max_generated.auto"),
                    0u8,
                ),
                ("optiscaler-anr-max-2x", SharedString::new_static("2×"), 1u8),
                ("optiscaler-anr-max-3x", SharedString::new_static("3×"), 2u8),
                ("optiscaler-anr-max-4x", SharedString::new_static("4×"), 3u8),
                ("optiscaler-anr-max-6x", SharedString::new_static("6×"), 5u8),
            ]
            .map(|(id, label, val)| {
                opti_option(
                    id,
                    label,
                    self.config.anr_fg_max_generated == val,
                    cx.listener(move |this, _, _, cx| {
                        this.config.anr_fg_max_generated = val;
                        this.config_initialized = true;
                        cx.notify();
                    }),
                )
            }),
            busy,
            cx,
        );
        rows.push(opti_row(
            t("settings.optiscaler.anr_fg.max_generated.label"),
            "opti-anr-max-gen",
            t("settings.optiscaler.anr_fg.max_generated.help"),
            false,
            max_gen_chips,
        ));

        let scene_cut_label = t("settings.optiscaler.anr_fg.scene_cut.label");
        let scene_cut_on = self.config.anr_fg_scene_cut.unwrap_or(true);
        rows.push(opti_row(
            scene_cut_label.clone(),
            "opti-anr-scene-cut",
            t("settings.optiscaler.anr_fg.scene_cut.help"),
            false,
            Switch::new("optiscaler-anr-scene-cut")
                .checked(scene_cut_on)
                .disabled(busy)
                .accessibility_label(scene_cut_label)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.config.anr_fg_scene_cut = if *on { None } else { Some(false) };
                    this.config_initialized = true;
                    cx.notify();
                }))
                .into_any_element(),
        ));
    }

    fn render_fg_conflict_banner(
        &self,
        engine: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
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
            ))
            .into_any_element()
    }

    fn render_anr_nightly_banner(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mut switch_btn = CapsuleBtn::outline(
            "optiscaler-anr-switch-nightly",
            t("settings.optiscaler.anr_fg.switch_nightly"),
        );
        switch_btn.size = Size::XSmall;
        switch_btn.disabled = busy;
        switch_btn.on_click = Some(Box::new(cx.listener(|this, _, window, cx| {
            this.set_channel(OptiscalerChannel::Nightly, window, cx);
        })));
        div()
            .w_full()
            .p_3()
            .border_b_1()
            .border_color(c.hairline)
            .child(status_banner(
                "optiscaler-anr-nightly-banner".into(),
                IconName::TriangleAlert,
                PillTone::Warning,
                t("settings.optiscaler.anr_fg.needs_nightly"),
                Some(switch_btn.into_any_element()),
                cx,
            ))
            .into_any_element()
    }
}
