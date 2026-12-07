use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, px, rems,
};
use irori_core::hud::{DEFAULT_TOGGLE_HUD, DEFAULT_TOGGLE_LOGGING, DEFAULT_TOGGLE_PRESET};
use irori_core::{HudOrientation, HudPreset};

use crate::widgets::{
    RowState, SegmentedOption, capsule_choice, field_row, group_heading, group_panel,
};

use super::HudPanel;
use super::helpers::{compact_slider_cell, metric_switch_row};
use super::position_grid::{position_label_index, render_mangohud_position_grid};

type SwitchChange = Box<dyn Fn(&bool, &mut Window, &mut App)>;
type ClickAction = Box<dyn Fn(&gpui_kit::ClickEvent, &mut Window, &mut App)>;

const fn cycle_pill_id(preset: HudPreset) -> &'static str {
    match preset {
        HudPreset::MinimalFps => "hud-cycle-pill-1",
        HudPreset::HorizontalCompact => "hud-cycle-pill-2",
        HudPreset::BalancedGaming => "hud-cycle-pill-3",
        HudPreset::FullDiagnostics => "hud-cycle-pill-4",
        HudPreset::Custom => "hud-cycle-pill-5",
        HudPreset::CustomHorizontal => "hud-cycle-pill-6",
    }
}

impl HudPanel {
    pub(super) fn has_shortcut_conflict(&self) -> bool {
        let p = self.active_mangohud();
        let hud = match p.toggle_hud.trim() {
            "" => DEFAULT_TOGGLE_HUD,
            s => s,
        };
        let preset = match p.toggle_preset.trim() {
            "" => DEFAULT_TOGGLE_PRESET,
            s => s,
        };
        if hud.eq_ignore_ascii_case(preset) {
            return true;
        }
        if p.benchmark_logging {
            let logging = match p.toggle_logging.trim() {
                "" => DEFAULT_TOGGLE_LOGGING,
                s => s,
            };
            if logging.eq_ignore_ascii_case(hud) || logging.eq_ignore_ascii_case(preset) {
                return true;
            }
        }
        false
    }

    pub(super) fn render_layout_tab(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let (border, muted_fg, bg, primary_fg, warning, radius) = {
            let t = cx.theme();
            (
                t.border,
                t.muted_foreground,
                t.background,
                t.primary_foreground,
                t.warning,
                t.radius,
            )
        };
        let p = self.active_mangohud();
        let font_def = (p.font_scale - 1.0).abs() < 0.01;
        let corner_def = p.round_corners == 8;
        let bg_def = (p.background_alpha - 0.5).abs() < 0.01;
        let alpha_def = (p.alpha - 1.0).abs() < 0.01;
        let layout_def =
            font_def && corner_def && bg_def && alpha_def && !p.hud_compact && !p.hud_no_margin;

        let pos_name = self.labels.position_labels[position_label_index(p.position)].clone();
        let weak_pos = cx.entity().downgrade();
        let pos_grid = render_mangohud_position_grid(
            p.position,
            p.orientation,
            &self.labels.position_labels,
            move |pos, _, window, cx| {
                let _ = weak_pos.update(cx, |this, cx| {
                    this.edit_mangohud(window, cx, |p| p.position = pos)
                });
            },
            cx,
        );

        let is_vertical = p.orientation == HudOrientation::Vertical;
        let orient_group = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name("hud-orientation-vertical".into()),
                    debug_id: "hud-orientation-vertical".into(),
                    label: self.labels.orientation_vertical.clone(),
                    tooltip: None,
                    selected: is_vertical,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.edit_mangohud(window, cx, |p| {
                            p.set_orientation(HudOrientation::Vertical)
                        });
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name("hud-orientation-horizontal".into()),
                    debug_id: "hud-orientation-horizontal".into(),
                    label: self.labels.orientation_horizontal.clone(),
                    tooltip: None,
                    selected: !is_vertical,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.edit_mangohud(window, cx, |p| {
                            p.set_orientation(HudOrientation::Horizontal)
                        });
                    })),
                },
            ],
            false,
            cx,
        );

        let switch_card = |id: &'static str,
                           label: SharedString,
                           help: SharedString,
                           checked: bool,
                           on_change: SwitchChange| {
            h_flex()
                .flex_1()
                .min_w(rems(11.5))
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(radius)
                .bg(bg)
                .border_1()
                .border_color(border)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .truncate()
                                .child(label.clone()),
                        )
                        .child(div().text_xs().text_color(muted_fg).truncate().child(help)),
                )
                .child(
                    Switch::new(id)
                        .checked(checked)
                        .accessibility_label(label)
                        .on_change(move |on, window, cx| on_change(on, window, cx)),
                )
        };

        let spacing_cards = h_flex()
            .w_full()
            .flex_wrap()
            .gap_2p5()
            .child(switch_card(
                "hud-layout-compact",
                self.labels.hud_compact_label.clone(),
                self.labels.hud_compact_help.clone(),
                p.hud_compact,
                Box::new(cx.listener(|this, on: &bool, window, cx| {
                    this.edit_mangohud(window, cx, |p| {
                        p.hud_compact = *on;
                        p.mark_custom();
                    });
                })),
            ))
            .child(switch_card(
                "hud-layout-no-margin",
                self.labels.hud_no_margin_label.clone(),
                self.labels.hud_no_margin_help.clone(),
                p.hud_no_margin,
                Box::new(cx.listener(|this, on: &bool, window, cx| {
                    this.edit_mangohud(window, cx, |p| p.hud_no_margin = *on);
                })),
            ));

        let pos_orient_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap_6()
            .px_4()
            .py_3p5()
            .child(
                v_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(self.labels.position_label.clone()),
                            )
                            .child(div().text_xs().text_color(muted_fg).child(pos_name)),
                    )
                    .child(pos_grid),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(self.labels.orientation_label.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(self.labels.orientation_help.clone()),
                                    ),
                            )
                            .child(orient_group),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .pt_3()
                            .border_t_1()
                            .border_color(border)
                            .gap_2()
                            .child(irori_ui::style::caption(
                                self.labels.layout_spacing_label.clone(),
                                cx,
                            ))
                            .child(spacing_cards),
                    ),
            );

        let rst_tip = self.labels.layout_reset_slider.clone();
        let sliders_grid = v_flex()
            .w_full()
            .px_4()
            .py_3p5()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .gap_8()
                    .child(compact_slider_cell(
                        self.labels.font_scale_label.clone(),
                        self.display.font_scale.clone(),
                        &self.font_scale_slider,
                        font_def,
                        "hud-slider-reset-font-scale",
                        rst_tip.clone(),
                        cx.listener(|this, _, w, cx| {
                            this.edit_mangohud(w, cx, |p| p.font_scale = 1.0)
                        }),
                        cx,
                    ))
                    .child(compact_slider_cell(
                        self.labels.round_corners_label.clone(),
                        self.display.round_corners.clone(),
                        &self.round_corners_slider,
                        corner_def,
                        "hud-slider-reset-round-corners",
                        rst_tip.clone(),
                        cx.listener(|this, _, w, cx| {
                            this.edit_mangohud(w, cx, |p| p.round_corners = 8)
                        }),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_8()
                    .child(compact_slider_cell(
                        self.labels.background_alpha_label.clone(),
                        self.display.background_alpha.clone(),
                        &self.bg_alpha_slider,
                        bg_def,
                        "hud-slider-reset-bg-alpha",
                        rst_tip.clone(),
                        cx.listener(|this, _, w, cx| {
                            this.edit_mangohud(w, cx, |p| p.background_alpha = 0.5)
                        }),
                        cx,
                    ))
                    .child(compact_slider_cell(
                        self.labels.alpha_label.clone(),
                        self.display.alpha.clone(),
                        &self.alpha_slider,
                        alpha_def,
                        "hud-slider-reset-alpha",
                        rst_tip,
                        cx.listener(|this, _, w, cx| this.edit_mangohud(w, cx, |p| p.alpha = 1.0)),
                        cx,
                    )),
            );

        let layout_section = v_flex()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .pt_2()
                    .pb_1()
                    .child(irori_ui::style::caption(
                        self.labels.group_overlay_layout.clone(),
                        cx,
                    ))
                    .child(
                        Button::new("hud-layout-reset")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RotateCcw)
                            .label(self.labels.layout_reset.clone())
                            .disabled(layout_def)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.reset_layout_defaults(w, cx)),
                            ),
                    ),
            )
            .child(
                group_panel(cx)
                    .child(pos_orient_row)
                    .child(div().border_t_1().border_color(border).child(sliders_grid)),
            );

        // Card 2: SHORTCUTS AND CYCLING
        let shortcut_row = field_row(
            RowState {
                label: self.labels.toggle_hud_label.clone(),
                help: self.labels.toggle_hud_help.clone(),
                ..Default::default()
            },
            self.shortcut.clone().into_any_element(),
            cx,
        );
        let start_hidden_row = metric_switch_row(
            "hud-layout-no-display",
            self.labels.no_display_label.clone(),
            self.display.start_hidden_help.clone(),
            p.no_display,
            cx.listener(|this, on: &bool, w, cx| this.edit_mangohud(w, cx, |p| p.no_display = *on)),
            cx,
        );
        let preset_shortcut_row = field_row(
            RowState {
                label: self.labels.toggle_preset_label.clone(),
                help: self.labels.toggle_preset_help.clone(),
                ..Default::default()
            },
            self.preset_shortcut.clone().into_any_element(),
            cx,
        );

        let conflict = self.has_shortcut_conflict();
        let mut cycle_pills = h_flex().w_full().flex_wrap().items_center().gap_1p5();
        for (ix, preset) in p.preset_cycle().into_iter().enumerate() {
            if ix > 0 {
                cycle_pills = cycle_pills.child(div().text_xs().text_color(muted_fg).child("→"));
            }
            let is_start = ix == 0;
            let name = self.labels.preset_name(preset).clone();
            let btn = if is_start {
                Button::new(cycle_pill_id(preset)).primary()
            } else {
                Button::new(cycle_pill_id(preset)).outline()
            };
            cycle_pills = cycle_pills.child(
                btn.xsmall()
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.edit_mangohud(w, cx, |p| p.apply_preset(preset));
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .when(is_start, |r| {
                                r.child(div().size(px(6.)).rounded_full().bg(primary_fg))
                            })
                            .child(div().text_xs().child(name)),
                    ),
            );
        }

        let cycle_footer = v_flex()
            .w_full()
            .px_4()
            .pb_3()
            .gap_2()
            .when(conflict, |v| {
                v.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(radius)
                        .bg(bg)
                        .border_1()
                        .border_color(warning)
                        .text_xs()
                        .text_color(warning)
                        .child(Icon::new(IconName::TriangleAlert).xsmall())
                        .child(div().flex_1().child(self.labels.shortcut_conflict.clone())),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .px_3()
                    .py_2p5()
                    .gap_2()
                    .rounded(radius)
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .child(self.labels.cycle_order_title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(self.labels.cycle_order_hint.clone()),
                            ),
                    )
                    .child(cycle_pills),
            );

        let wayland_footer = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .px_4()
            .py_2p5()
            .bg(bg.opacity(0.45))
            .text_xs()
            .text_color(muted_fg)
            .child(Icon::new(IconName::Info).xsmall())
            .child(div().flex_1().child(self.labels.wayland_note.clone()));

        let shortcuts_section = v_flex()
            .w_full()
            .child(group_heading(
                self.labels.group_shortcuts_cycling.clone(),
                cx,
            ))
            .child(
                group_panel(cx)
                    .child(shortcut_row)
                    .child(
                        div()
                            .border_t_1()
                            .border_color(border)
                            .child(start_hidden_row),
                    )
                    .child(
                        div().border_t_1().border_color(border).child(
                            v_flex()
                                .w_full()
                                .child(preset_shortcut_row)
                                .child(cycle_footer),
                        ),
                    )
                    .child(
                        div()
                            .border_t_1()
                            .border_color(border)
                            .child(wayland_footer),
                    ),
            );

        let logging_enable_row = metric_switch_row(
            "hud-logging-enabled",
            self.labels.logging_enable_label.clone(),
            self.labels.logging_enable_help.clone(),
            p.benchmark_logging,
            cx.listener(|this, on: &bool, w, cx| {
                this.edit_mangohud(w, cx, |p| p.benchmark_logging = *on);
            }),
            cx,
        );
        let logging_shortcut_row = field_row(
            RowState {
                label: self.labels.logging_shortcut_label.clone(),
                help: self.labels.logging_shortcut_help.clone(),
                ..Default::default()
            },
            self.logging_shortcut.clone().into_any_element(),
            cx,
        );
        let has_custom_log_dir = !p.log_output_folder.trim().is_empty();
        let logging_folder_controls = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(
                Button::new("hud-logging-choose-folder")
                    .outline()
                    .small()
                    .icon(IconName::FolderOpen)
                    .label(self.labels.logging_choose_folder.clone())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_log_output_folder(window, cx);
                    })),
            )
            .when(has_custom_log_dir, |row| {
                row.child(
                    Button::new("hud-logging-open-folder")
                        .ghost()
                        .small()
                        .label(self.labels.logging_open_folder.clone())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_log_output_folder(cx);
                        })),
                )
                .child(
                    Button::new("hud-logging-reset-folder")
                        .ghost()
                        .xsmall()
                        .icon(IconName::RotateCcw)
                        .tooltip(self.labels.logging_reset_folder.clone())
                        .accessibility_label(self.labels.logging_reset_folder.clone())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.edit_mangohud(window, cx, |p| p.log_output_folder.clear());
                        })),
                )
            });
        let logging_folder_row = field_row(
            RowState {
                label: self.labels.logging_folder_label.clone(),
                help: self.display.log_output_display.clone(),
                ..Default::default()
            },
            logging_folder_controls.into_any_element(),
            cx,
        );
        let logging_section = v_flex()
            .w_full()
            .child(group_heading(self.labels.group_logging.clone(), cx))
            .child(
                group_panel(cx)
                    .child(logging_enable_row)
                    .when(p.benchmark_logging, |panel| {
                        panel
                            .child(
                                div()
                                    .border_t_1()
                                    .border_color(border)
                                    .child(logging_shortcut_row),
                            )
                            .child(
                                div()
                                    .border_t_1()
                                    .border_color(border)
                                    .child(logging_folder_row),
                            )
                    }),
            );

        if wide {
            v_flex()
                .w_full()
                .gap_3()
                .child(layout_section)
                .child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(shortcuts_section))
                        .child(div().flex_1().min_w_0().child(logging_section)),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .child(layout_section)
                .child(shortcuts_section)
                .child(logging_section)
                .into_any_element()
        }
    }

    pub(super) fn render_hardware_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let (border, muted_fg) = (cx.theme().border, cx.theme().muted_foreground);
        let profile = self.active_mangohud();

        let gpu_select_row = field_row(
            RowState {
                label: self.labels.gpu_selection_label.clone(),
                help: self.labels.gpu_selection_help.clone(),
                ..Default::default()
            },
            Select::new(&self.gpu_select)
                .id("hud-gpu-select")
                .accessibility_label(self.labels.gpu_selection_label.clone())
                .w_64()
                .into_any_element(),
            cx,
        );

        let label_col = |title: SharedString,
                         input: &Entity<InputState>,
                         reset_id: &'static str,
                         empty: bool,
                         on_reset: ClickAction| {
            v_flex()
                .flex_1()
                .min_w(rems(13.))
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(muted_fg)
                        .child(title),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(Input::new(input).small().flex_1())
                        .child(
                            Button::new(reset_id)
                                .ghost()
                                .xsmall()
                                .icon(IconName::RotateCcw)
                                .tooltip(self.labels.label_reset.clone())
                                .disabled(empty)
                                .on_click(move |ev, w, cx| on_reset(ev, w, cx)),
                        ),
                )
        };

        let labels_section = v_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(self.labels.labels_override_label.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(self.labels.labels_override_help.clone()),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_4()
                    .child(label_col(
                        self.labels.gpu_label_label.clone(),
                        &self.gpu_label_input,
                        "hud-gpu-label-reset",
                        profile.gpu_label_override.is_empty(),
                        Box::new(cx.listener(|this, _, w, cx| {
                            this.gpu_label_input
                                .update(cx, |s, cx| s.set_value("", w, cx));
                            this.edit_mangohud(w, cx, |p| p.gpu_label_override.clear());
                        })),
                    ))
                    .child(label_col(
                        self.labels.cpu_label_label.clone(),
                        &self.cpu_label_input,
                        "hud-cpu-label-reset",
                        profile.cpu_label_override.is_empty(),
                        Box::new(cx.listener(|this, _, w, cx| {
                            this.cpu_label_input
                                .update(cx, |s, cx| s.set_value("", w, cx));
                            this.edit_mangohud(w, cx, |p| p.cpu_label_override.clear());
                        })),
                    )),
            );

        v_flex()
            .w_full()
            .child(group_heading(self.labels.group_hardware.clone(), cx))
            .child(
                group_panel(cx).child(gpu_select_row).child(
                    div()
                        .border_t_1()
                        .border_color(border)
                        .child(labels_section),
                ),
            )
            .into_any_element()
    }
}
