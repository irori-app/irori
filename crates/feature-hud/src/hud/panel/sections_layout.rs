use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, Entity, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div, rems,
};
use irori_settings_schema::{
    GpuSelection, HudOrientation, MangoHudProfile,
    hud::{DEFAULT_TOGGLE_HUD, DEFAULT_TOGGLE_LOGGING, DEFAULT_TOGGLE_PRESET},
};
use irori_ui::components::{
    CapsuleBtn, PillTone, SectionCard, SettingRow, capsule_input_shell, divided_stack,
    status_banner,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::hud::shortcut_recorder::{ShortcutRecorder, format_shortcut_display};
use irori_ui::settings_widgets::{capsule_choice, group_heading, group_panel};

use super::HudPanel;
use super::helpers::{
    info_button, metric_chip, metric_switch_row, metric_tip, reset_icon_btn, seg_opt,
};
use super::position_grid::{position_label, render_mangohud_position_grid};

const SLIDER_ROWS: [[(&str, usize, &str); 2]; 2] = [
    [
        (
            "settings.hud.font_scale.label",
            1,
            "hud-slider-reset-font-scale",
        ),
        (
            "settings.hud.round_corners.label",
            0,
            "hud-slider-reset-round-corners",
        ),
    ],
    [
        (
            "settings.hud.background_alpha.label",
            2,
            "hud-slider-reset-bg-alpha",
        ),
        ("settings.hud.alpha.label", 3, "hud-slider-reset-alpha"),
    ],
];

fn pct(v: f32) -> SharedString {
    SharedString::from(format!("{}%", (v * 100.0).round() as u32))
}

fn slider_display(p: &MangoHudProfile, ix: usize) -> (SharedString, bool) {
    match ix {
        0 => (
            SharedString::from(format!("{} px", p.round_corners)),
            p.round_corners == 8,
        ),
        1 => (pct(p.font_scale), (p.font_scale - 1.0).abs() < 0.01),
        2 => (
            pct(p.background_alpha),
            (p.background_alpha - 0.5).abs() < 0.01,
        ),
        _ => (pct(p.alpha), (p.alpha - 1.0).abs() < 0.01),
    }
}

fn reset_slider(p: &mut MangoHudProfile, ix: usize) {
    match ix {
        0 => p.round_corners = 8,
        1 => p.font_scale = 1.0,
        2 => p.background_alpha = 0.5,
        _ => p.alpha = 1.0,
    }
}

fn shortcut_field_row(
    label: SharedString,
    tip_id: &'static str,
    help: SharedString,
    recorder: &Entity<ShortcutRecorder>,
) -> AnyElement {
    SettingRow::new(label, recorder.clone().into_any_element())
        .tooltip(SharedString::new_static(tip_id), help)
        .into_any_element()
}

impl HudPanel {
    pub(super) fn has_shortcut_conflict(&self) -> bool {
        fn eff<'a>(s: &'a str, d: &'a str) -> &'a str {
            match s.trim() {
                "" => d,
                v => v,
            }
        }
        let p = self.active_mangohud();
        let (hud, preset) = (
            eff(&p.toggle_hud, DEFAULT_TOGGLE_HUD),
            eff(&p.toggle_preset, DEFAULT_TOGGLE_PRESET),
        );
        hud.eq_ignore_ascii_case(preset)
            || (p.benchmark_logging && {
                let log = eff(&p.toggle_logging, DEFAULT_TOGGLE_LOGGING);
                log.eq_ignore_ascii_case(hud) || log.eq_ignore_ascii_case(preset)
            })
    }

    fn render_pos_orient_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let p = self.active_mangohud();
        let weak_pos = cx.entity().downgrade();
        let pos_grid = render_mangohud_position_grid(
            p.position,
            p.orientation,
            move |pos, _, w, cx| {
                let _ = weak_pos.update(cx, |this, cx| {
                    this.edit_mangohud(w, cx, |p| p.position = pos)
                });
            },
            cx,
        );
        let is_v = p.orientation == HudOrientation::Vertical;
        let next = self.next_layout(cx);
        let choices = [
            (
                "hud-orientation-vertical",
                "settings.hud.orientation.vertical",
                HudOrientation::Vertical,
                is_v,
                false,
            ),
            (
                "hud-orientation-horizontal",
                "settings.hud.orientation.horizontal",
                HudOrientation::Horizontal,
                !is_v && (!next || !p.next_auto_wrap),
                false,
            ),
            (
                "hud-orientation-auto",
                "settings.option.fps_limiter.auto",
                HudOrientation::Horizontal,
                !is_v && p.next_auto_wrap,
                true,
            ),
        ];
        let orient_group = capsule_choice(
            choices.into_iter().take(if next { 3 } else { 2 }).map(
                |(id, key, orient, sel, auto)| {
                    seg_opt(
                        id,
                        t(key),
                        sel,
                        cx.listener(move |this, _, w, cx| {
                            this.edit_mangohud(w, cx, |p| {
                                if next {
                                    p.orientation = orient;
                                    p.next_auto_wrap = auto;
                                    p.mark_custom();
                                } else {
                                    p.set_orientation(orient);
                                }
                            })
                        }),
                    )
                },
            ),
            false,
            cx,
        );
        let pos_header = h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .child(t("settings.hud.position.label")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(position_label(p.position)),
            );
        let pos_col = v_flex()
            .flex_shrink_0()
            .gap_2()
            .child(pos_header)
            .child(pos_grid);

        let compact_chip = metric_chip(
            "hud-layout-compact",
            t("settings.hud.hud_compact.label"),
            t("settings.hud.hud_compact.help"),
            p.hud_compact,
            cx.listener(|this, _, w, cx| {
                this.edit_mangohud(w, cx, |p| {
                    p.hud_compact = !p.hud_compact;
                    p.mark_custom();
                });
            }),
            cx,
        );
        let no_margin_chip = metric_chip(
            "hud-layout-no-margin",
            t("settings.hud.hud_no_margin.label"),
            t("settings.hud.hud_no_margin.help"),
            p.hud_no_margin,
            cx.listener(|this, _, w, cx| {
                this.edit_mangohud(w, cx, |p| p.hud_no_margin = !p.hud_no_margin);
            }),
            cx,
        );
        let spacing_block = v_flex()
            .w_full()
            .pt_2p5()
            .border_t_1()
            .border_color(c.hairline)
            .gap_1p5()
            .child(irori_ui::style::caption(
                t("settings.hud.layout.spacing_label"),
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1p5()
                    .child(compact_chip)
                    .child(no_margin_chip),
            );

        let orient_header = h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .child(t("settings.hud.orientation.label")),
            )
            .child(info_button(
                "hud-orientation-info",
                t(if next {
                    "settings.hud.bar.help"
                } else {
                    "settings.hud.orientation.help"
                }),
            ));
        let right_col = v_flex()
            .flex_1()
            .min_w(rems(12.))
            .gap_3()
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(orient_header)
                    .child(orient_group),
            )
            .child(spacing_block);

        h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap_4()
            .px_4()
            .py_3p5()
            .when(!self.next_layout(cx), |d| d.child(pos_col))
            .child(right_col)
            .into_any_element()
    }

    fn render_logging_section(&self, cx: &mut Context<Self>) -> SectionCard {
        let p = self.active_mangohud();
        let mut rows = vec![metric_switch_row(
            "hud-logging-enabled",
            "hud-logging-enabled-tip",
            t("settings.hud.logging.enable_label"),
            t("settings.hud.logging.enable_help"),
            p.benchmark_logging,
            false,
            cx.listener(|this, on: &bool, w, cx| {
                this.edit_mangohud(w, cx, |p| p.benchmark_logging = *on)
            }),
        )];
        if p.benchmark_logging {
            let has_dir = !p.log_output_folder.trim().is_empty();
            let folder_display = if has_dir {
                SharedString::from(p.log_output_folder.clone())
            } else {
                t("settings.hud.logging.folder_default")
            };
            let open_btn = has_dir.then(|| CapsuleBtn {
                on_click: Some(Box::new(
                    cx.listener(|this, _, _, cx| this.open_log_output_folder(cx)),
                )),
                ..CapsuleBtn::ghost(
                    "hud-logging-open-folder",
                    t("settings.hud.logging.open_folder"),
                )
            });
            let reset_btn = has_dir.then(|| {
                reset_icon_btn(
                    "hud-logging-reset-folder",
                    t("settings.hud.logging.reset_folder"),
                    false,
                    cx.listener(|this, _, w, cx| {
                        this.edit_mangohud(w, cx, |p| p.log_output_folder.clear())
                    }),
                )
            });
            let controls = h_flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .child(CapsuleBtn {
                    icon: Some(IconName::FolderOpen),
                    on_click: Some(Box::new(cx.listener(|this, _, w, cx| {
                        this.choose_log_output_folder(w, cx);
                    }))),
                    ..CapsuleBtn::outline(
                        "hud-logging-choose-folder",
                        t("settings.hud.logging.choose_folder"),
                    )
                })
                .children(open_btn)
                .children(reset_btn);
            rows.push(shortcut_field_row(
                t("settings.hud.logging.shortcut_label"),
                "hud-logging-shortcut-tip",
                t("settings.hud.logging.shortcut_help"),
                &self.logging_shortcut,
            ));
            rows.push(
                SettingRow::new(
                    t("settings.hud.logging.folder_label"),
                    controls.into_any_element(),
                )
                .help(folder_display)
                .into_any_element(),
            );
        }
        SectionCard::new()
            .title(t("settings.hud.group.logging"))
            .rows(rows)
    }

    pub(super) fn render_preview_scale(&self, cx: &mut Context<Self>) -> Div {
        h_flex().w_full().px_3().child(self.render_slider_cell(
            "settings.hud.font_scale.label",
            1,
            "hud-slider-reset-font-scale",
            t("settings.hud.layout.reset_slider"),
            cx,
        ))
    }

    pub(super) fn render_slider_cell(
        &self,
        key: &str,
        ix: usize,
        reset_id: &'static str,
        reset_tip: SharedString,
        cx: &mut Context<Self>,
    ) -> Div {
        let (value_label, is_default) = slider_display(self.active_mangohud(), ix);
        let val = div()
            .text_xs()
            .font_family(cx.theme().mono_font_family.clone())
            .text_color(UiColors::of(cx).muted)
            .child(value_label);
        let on_reset = cx.listener(move |this, _, w, cx| {
            this.edit_mangohud(w, cx, |p| reset_slider(p, ix));
        });
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().font_medium().child(t(key)))
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(val)
                    .child(reset_icon_btn(reset_id, reset_tip, is_default, on_reset)),
            );
        v_flex()
            .flex_1()
            .min_w(rems(11.))
            .gap_1()
            .child(header)
            .child(Slider::new(&self.sliders[ix]))
    }

    pub(super) fn render_layout_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.active_mangohud();
        let is_rtss = self.backend == irori_settings_schema::HudBackend::Rtss;
        if self.next_layout(cx) {
            return v_flex()
                .gap_2()
                .child(self.render_pos_orient_row(cx))
                .child(self.render_preview_scale(cx))
                .child(CapsuleBtn {
                    icon: Some(IconName::RotateCcw),
                    on_click: Some(Box::new(
                        cx.listener(|this, _, w, cx| this.reset_layout_defaults(w, cx)),
                    )),
                    ..CapsuleBtn::ghost("hud-layout-reset", t("settings.hud.layout.reset"))
                })
                .into_any_element();
        }
        let layout_def = (0..4).all(|ix| (is_rtss && ix == 0) || slider_display(p, ix).1)
            && !p.hud_compact
            && !p.hud_no_margin
            && p.orientation == HudOrientation::Vertical
            && p.position == irori_settings_schema::HudPosition::TopLeft;
        let rst_tip = t("settings.hud.layout.reset_slider");
        let sliders_grid = v_flex()
            .w_full()
            .px_4()
            .py_3p5()
            .gap_4()
            .children(SLIDER_ROWS.iter().map(|pair| {
                h_flex().w_full().flex_wrap().gap_x_8().gap_y_3().children(
                    pair.iter()
                        .filter(|&&(_, ix, _)| if is_rtss { ix != 0 } else { ix != 1 })
                        .map(|&(key, ix, rst_id)| {
                            self.render_slider_cell(key, ix, rst_id, rst_tip.clone(), cx)
                        }),
                )
            }))
            .into_any_element();

        let layout_section = SectionCard::new()
            .first(true)
            .title(t("settings.hud.group.overlay_layout"))
            .header_trailing(
                CapsuleBtn {
                    size: Size::XSmall,
                    icon: Some(IconName::RotateCcw),
                    disabled: layout_def,
                    on_click: Some(Box::new(
                        cx.listener(|this, _, w, cx| this.reset_layout_defaults(w, cx)),
                    )),
                    ..CapsuleBtn::ghost("hud-layout-reset", t("settings.hud.layout.reset"))
                }
                .into_any_element(),
            )
            .rows(vec![self.render_pos_orient_row(cx), sliders_grid]);

        layout_section.into_any_element()
    }
    pub(super) fn render_layout_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_2()
            .child(self.render_layout_controls(cx))
            .child(self.render_extra_controls(cx))
            .into_any_element()
    }
    pub(super) fn render_extra_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.active_mangohud();
        let next = self.next_layout(cx);
        let toggle_key = format_shortcut_display(match p.toggle_hud.trim() {
            "" => DEFAULT_TOGGLE_HUD,
            s => s,
        });
        let conflict_row = (!next && self.has_shortcut_conflict()).then(|| {
            let banner = status_banner(
                ElementId::Name("hud-shortcut-conflict".into()),
                IconName::TriangleAlert,
                PillTone::Warning,
                t("settings.hud.shortcut.conflict"),
                None,
                cx,
            );
            div()
                .w_full()
                .px_4()
                .py_2()
                .child(banner)
                .into_any_element()
        });
        let mut shortcuts_section =
            SectionCard::new().title(t("settings.hud.group.shortcuts_cycling"));
        if self.fps_form.is_none() {
            shortcuts_section = shortcuts_section.row(shortcut_field_row(
                t("settings.hud.toggle_hud.label"),
                "hud-toggle-shortcut-tip",
                if cfg!(target_os = "linux") {
                    metric_tip(
                        "settings.hud.toggle_hud.help",
                        "settings.hud.shortcut.wayland_note",
                    )
                } else {
                    t("settings.hud.toggle_hud.help")
                },
                &self.shortcut,
            ));
        }
        let mut rows = vec![metric_switch_row(
            "hud-layout-no-display",
            "hud-layout-no-display-tip",
            t("settings.hud.no_display.label"),
            t_args(
                "settings.hud.no_display.help_with_key",
                &[("key", &toggle_key)],
            ),
            p.no_display,
            false,
            cx.listener(|this, on: &bool, w, cx| this.edit_mangohud(w, cx, |p| p.no_display = *on)),
        )];
        if !next {
            rows.push(shortcut_field_row(
                t("settings.hud.toggle_preset.label"),
                "hud-preset-shortcut-tip",
                t("settings.hud.toggle_preset.help"),
                &self.preset_shortcut,
            ));
        }
        let shortcuts_section = shortcuts_section.rows(rows).opt_row(conflict_row);

        v_flex()
            .w_full()
            .gap_2()
            .child(shortcuts_section)
            .when(!next, |v| v.child(self.render_logging_section(cx)))
            .into_any_element()
    }

    pub(super) fn render_hardware_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let p = self.active_mangohud();
        let show_gpu = self.env.gpus.len() > 1 || p.gpu_selection != GpuSelection::AutoDedicated;

        let mut rows = Vec::with_capacity(3);
        if show_gpu {
            let label = t("settings.hud.gpu_selection.label");
            rows.push(
                SettingRow::new(
                    label.clone(),
                    capsule_input_shell(cx)
                        .w_64()
                        .child(
                            Select::new(&self.gpu_select)
                                .id("hud-gpu-select")
                                .appearance(false)
                                .accessibility_label(label)
                                .w_full(),
                        )
                        .into_any_element(),
                )
                .tooltip(
                    SharedString::new_static("hud-gpu-selection-tip"),
                    t("settings.hud.gpu_selection.help"),
                )
                .into_any_element(),
            );
        }

        if self.fps_form.is_some() {
            return v_flex().children(rows).into_any_element();
        }
        let label_field = |key: &str,
                           input: &Entity<InputState>,
                           rst_id: &'static str,
                           empty: bool,
                           clear_fn: fn(&mut MangoHudProfile),
                           cx: &mut Context<Self>| {
            let input_ref = input.clone();
            let reset = (!empty).then(|| {
                reset_icon_btn(
                    rst_id,
                    t("settings.hud.label.reset"),
                    false,
                    cx.listener(move |this, _, w, cx| {
                        input_ref.update(cx, |s, cx| s.set_value("", w, cx));
                        this.edit_mangohud(w, cx, clear_fn);
                    }),
                )
            });
            let shell = capsule_input_shell(cx)
                .flex_1()
                .child(Input::new(input).appearance(false).small());
            v_flex()
                .flex_1()
                .min_w(rems(13.))
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(c.muted)
                        .child(t(key)),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(shell)
                        .children(reset),
                )
        };
        let gpu_field = label_field(
            "settings.hud.gpu_label.label",
            &self.gpu_label_input,
            "hud-gpu-label-reset",
            p.gpu_label_override.is_empty(),
            |p| p.gpu_label_override.clear(),
            cx,
        );
        let cpu_field = label_field(
            "settings.hud.cpu_label.label",
            &self.cpu_label_input,
            "hud-cpu-label-reset",
            p.cpu_label_override.is_empty(),
            |p| p.cpu_label_override.clear(),
            cx,
        );
        let override_hdr = show_gpu.then(|| {
            h_flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .child(t("settings.hud.labels_override.label")),
                )
                .child(info_button(
                    "hud-labels-override-info",
                    t("settings.hud.labels_override.help"),
                ))
        });
        rows.push(
            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .children(override_hdr)
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap_4()
                        .child(gpu_field)
                        .child(cpu_field),
                )
                .into_any_element(),
        );

        rows.push(metric_switch_row(
            "hud-metric-fps-use-label",
            "hud-metric-fps-use-label-tip",
            t("settings.hud.metric.fps_use_label"),
            t("settings.hud.metric.fps_use_label_help"),
            p.fps_use_label,
            !p.fps,
            cx.listener(|this, on: &bool, w, cx| {
                this.edit_mangohud(w, cx, |p| p.fps_use_label = *on)
            }),
        ));

        let heading = if show_gpu {
            group_heading(t("settings.hud.group.hardware"), cx).into_any_element()
        } else {
            h_flex()
                .items_center()
                .gap_1()
                .pt_2()
                .pb_1()
                .child(irori_ui::style::caption(t("settings.hud.group.labels"), cx))
                .child(info_button(
                    "hud-labels-override-info",
                    t("settings.hud.labels_override.help"),
                ))
                .into_any_element()
        };

        v_flex()
            .w_full()
            .child(heading)
            .child(group_panel(cx).child(divided_stack(rows, cx)))
            .into_any_element()
    }
}
