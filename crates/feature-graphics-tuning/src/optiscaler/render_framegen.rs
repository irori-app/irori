//! OptiScaler generation provider and manual routing.
use super::controls::{picker, row};
use super::render_ready::opti_option;
use super::*;
use gpui_kit::InteractiveElement as _;
use gpui_kit::component::Size;

impl OptiscalerPanel {
    pub(super) fn render_framegen_editor(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let is_nvidia = self.config.gpu_driver == GpuDriverMode::Nvidia;
        let anr_supported = !cfg!(target_os = "macos");
        let anr_on = anr_supported && self.config.enable_anr_fg;
        let manual_fg_disabled = busy || anr_on;

        let fg_input_chips = picker(
            "optiscaler-fg-input",
            FgInput::ALL.iter().map(|&choice| {
                opti_option(
                    format!("optiscaler-fg-in-{}", choice.as_ini_value()),
                    fg_input_label(choice),
                    self.config.fg_input == choice,
                    cx.listener(move |this, _, window, cx| {
                        this.edit_fg(|c| c.fg_input = choice, window, cx)
                    }),
                )
            }),
            manual_fg_disabled,
        );

        let fg_output_chips = picker(
            "optiscaler-fg-output",
            FgOutput::ALL.iter().map(|&choice| {
                opti_option(
                    format!("optiscaler-fg-out-{}", choice.as_ini_value()),
                    fg_output_display(choice),
                    self.config.fg_output == choice,
                    cx.listener(move |this, _, window, cx| {
                        this.edit_fg(|c| c.fg_output = choice, window, cx)
                    }),
                )
            }),
            manual_fg_disabled,
        );

        let streamline_group = picker(
            "optiscaler-streamline",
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
        );

        let show_mlfg = (cfg!(target_os = "linux") && !is_nvidia) || self.config.force_mlfg_rdna3;
        let mut rows = Vec::new();
        if anr_supported {
            self.push_anr_fg_rows(&mut rows, anr_on, busy, cx);
        }
        if anr_on {
            rows.push(row(
                "opti-anr-io",
                t("settings.optiscaler.fg_input.label"),
                Some(t("settings.optiscaler.anr_fg.manual")),
                t("settings.optiscaler.anr_fg.help"),
                Pill::neutral("ANR FG".into()).into_any_element(),
                cx,
            ));
        } else {
            rows.push(row(
                "opti-fg-input",
                t("settings.optiscaler.fg_input.label"),
                None,
                t("settings.optiscaler.fg_input.help"),
                fg_input_chips,
                cx,
            ));
            rows.push(row(
                "opti-fg-output",
                t("settings.optiscaler.fg_output.label"),
                None,
                t("settings.optiscaler.fg_output.help"),
                fg_output_chips,
                cx,
            ));
        }
        if show_mlfg && !anr_on {
            let label = t("settings.optiscaler.mlfg_rdna3.label");
            rows.push(row(
                "opti-mlfg-rdna3",
                label.clone(),
                None,
                t("settings.optiscaler.mlfg_rdna3.help"),
                Switch::new("optiscaler-force-mlfg-rdna3")
                    .checked(self.config.force_mlfg_rdna3)
                    .disabled(busy)
                    .accessibility_label(label)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.config.force_mlfg_rdna3 = *on;
                        this.config_initialized = true;
                        cx.notify();
                    }))
                    .into_any_element(),
                cx,
            ));
        }
        rows.push(row(
            "opti-streamline",
            t("settings.optiscaler.streamline.label"),
            None,
            t("settings.optiscaler.streamline.help"),
            streamline_group,
            cx,
        ));
        divided_stack(rows, cx)
    }

    /// Use the same confirmation and pending draft from the standalone and embedded editors.
    pub(crate) fn start_anr_button(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if cfg!(target_os = "macos") || self.config.enable_anr_fg {
            return None;
        }
        let text = t(if self.config.channel == OptiscalerChannel::Nightly {
            "settings.optiscaler.anr_fg.enable"
        } else {
            "settings.optiscaler.anr_fg.start"
        });
        Some(
            Button::new(id)
                .small()
                .outline()
                .icon(IconName::Sparkles)
                .label(text)
                .debug_selector(move || id.into())
                .disabled(self.busy.is_some())
                .on_click(cx.listener(|p, _, w, cx| p.toggle_anr(true, w, cx)))
                .into_any_element(),
        )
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

        let toggle = if anr_on {
            Some(
                Switch::new("optiscaler-anr-fg")
                    .checked(true)
                    .disabled(busy)
                    .accessibility_label(anr_label.clone())
                    .on_change(cx.listener(|p, _, w, cx| p.toggle_anr(false, w, cx)))
                    .into_any_element(),
            )
        } else {
            self.start_anr_button("optiscaler-anr-fg", cx)
        };
        let control = h_flex()
            .flex_wrap()
            .gap_1()
            .items_center()
            .when(anr_on, |r| {
                r.when_some(self.config.anr_fg_version.clone(), |r, v| {
                    r.child(Pill::neutral(v.into()))
                })
            })
            .child(anr_link)
            .children(toggle);
        rows.push(row(
            "opti-anr-fg",
            anr_label,
            Some(t("settings.optiscaler.anr_fg.short")),
            t("settings.optiscaler.anr_fg.help"),
            control.into_any_element(),
            cx,
        ));
        if !anr_on {
            return;
        }

        let max_gen_chips = picker(
            "optiscaler-anr-max-auto",
            [
                (
                    "optiscaler-anr-max-auto",
                    t("settings.optiscaler.anr_fg.max_generated.auto"),
                    0u8,
                ),
                ("optiscaler-anr-max-2x", SharedString::new_static("2×"), 1u8),
                ("optiscaler-anr-max-3x", SharedString::new_static("3×"), 2u8),
                ("optiscaler-anr-max-4x", SharedString::new_static("4×"), 3u8),
                ("optiscaler-anr-max-5x", SharedString::new_static("5×"), 4u8),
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
        );
        rows.push(row(
            "opti-anr-max-gen",
            t("settings.optiscaler.anr_fg.max_generated.label"),
            None,
            t("settings.optiscaler.anr_fg.max_generated.help"),
            max_gen_chips,
            cx,
        ));
        let label = t("settings.optiscaler.anr_fg.scene_cut.label");
        rows.push(row(
            "opti-anr-scene-cut",
            label.clone(),
            None,
            t("settings.optiscaler.anr_fg.scene_cut.help"),
            Switch::new("optiscaler-anr-scene-cut")
                .checked(self.config.anr_fg_scene_cut.unwrap_or(true))
                .disabled(busy)
                .accessibility_label(label)
                .on_change(cx.listener(|p, on: &bool, _, cx| {
                    p.config.anr_fg_scene_cut = (!*on).then_some(false);
                    p.config_initialized = true;
                    cx.notify();
                }))
                .into_any_element(),
            cx,
        ));
    }
}
