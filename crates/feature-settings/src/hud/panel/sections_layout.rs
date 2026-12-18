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
    Styled as _, Window, div, rems,
};
use irori_core::hud::{DEFAULT_TOGGLE_HUD, DEFAULT_TOGGLE_LOGGING, DEFAULT_TOGGLE_PRESET};
use irori_core::{GpuSelection, HudOrientation};
use irori_ui::surface::hairline_color;

use crate::widgets::{
    CAPSULE_RADIUS, RowState, SegmentedOption, capsule_choice, capsule_input_shell, field_row,
    group_heading, group_panel,
};

use super::HudPanel;
use super::helpers::{compact_slider_cell, info_button, metric_chip, metric_switch_row};
use super::position_grid::{position_label_index, render_mangohud_position_grid};

type ClickAction = Box<dyn Fn(&gpui_kit::ClickEvent, &mut Window, &mut App)>;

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

    pub(super) fn render_layout_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let (muted_fg, bg, warning, radius) = {
            let t = cx.theme();
            (t.muted_foreground, t.background, t.warning, t.radius)
        };
        let border = hairline_color(cx);
        let p = self.active_mangohud();
        let is_rtss = self.backend == irori_core::HudBackend::Rtss;
        let font_def = (p.font_scale - 1.0).abs() < 0.01;
        let corner_def = is_rtss || p.round_corners == 8;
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

        let spacing_chips = h_flex()
            .w_full()
            .flex_wrap()
            .gap_1p5()
            .child(metric_chip(
                "hud-layout-compact",
                self.labels.hud_compact_label.clone(),
                self.labels.hud_compact_help.clone(),
                p.hud_compact,
                cx.listener(|this, _, window, cx| {
                    this.edit_mangohud(window, cx, |p| {
                        p.hud_compact = !p.hud_compact;
                        p.mark_custom();
                    });
                }),
                cx,
            ))
            .child(metric_chip(
                "hud-layout-no-margin",
                self.labels.hud_no_margin_label.clone(),
                self.labels.hud_no_margin_help.clone(),
                p.hud_no_margin,
                cx.listener(|this, _, window, cx| {
                    this.edit_mangohud(window, cx, |p| p.hud_no_margin = !p.hud_no_margin);
                }),
                cx,
            ));

        let pos_orient_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap_4()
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
                    .min_w(rems(12.))
                    .gap_3()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .child(self.labels.orientation_label.clone()),
                                    )
                                    .child(info_button(
                                        "hud-orientation-info",
                                        self.labels.orientation_help.clone(),
                                    )),
                            )
                            .child(orient_group),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .pt_2p5()
                            .border_t_1()
                            .border_color(border)
                            .gap_1p5()
                            .child(irori_ui::style::caption(
                                self.labels.layout_spacing_label.clone(),
                                cx,
                            ))
                            .child(spacing_chips),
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
                    .flex_wrap()
                    .gap_x_8()
                    .gap_y_3()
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
                    .when(!is_rtss, |row| {
                        row.child(compact_slider_cell(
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
                        ))
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_x_8()
                    .gap_y_3()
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
                            .rounded(CAPSULE_RADIUS)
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

        // Card 2: SHORTCUTS
        let shortcut_row = field_row(
            RowState {
                label: self.labels.toggle_hud_label.clone(),
                tooltip: Some((
                    SharedString::new_static("hud-toggle-shortcut-tip"),
                    self.labels.toggle_hud_help.clone(),
                )),
                ..Default::default()
            },
            self.shortcut.clone().into_any_element(),
            cx,
        );
        let start_hidden_row = metric_switch_row(
            "hud-layout-no-display",
            "hud-layout-no-display-tip",
            self.labels.no_display_label.clone(),
            self.display.start_hidden_help.clone(),
            p.no_display,
            cx.listener(|this, on: &bool, w, cx| this.edit_mangohud(w, cx, |p| p.no_display = *on)),
            cx,
        );
        let preset_shortcut_row = field_row(
            RowState {
                label: self.labels.toggle_preset_label.clone(),
                tooltip: Some((
                    SharedString::new_static("hud-preset-shortcut-tip"),
                    self.labels.toggle_preset_help.clone(),
                )),
                ..Default::default()
            },
            self.preset_shortcut.clone().into_any_element(),
            cx,
        );

        let conflict = self.has_shortcut_conflict();
        let warning_fg =
            irori_ui::style::legible(warning, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
        let conflict_banner = conflict.then(|| {
            div().w_full().px_4().pb_3().child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(radius)
                    .bg(warning.opacity(0.08))
                    .border_1()
                    .border_color(warning.opacity(0.4))
                    .text_xs()
                    .text_color(warning_fg)
                    .child(Icon::new(IconName::TriangleAlert).xsmall())
                    .child(div().flex_1().child(self.labels.shortcut_conflict.clone())),
            )
        });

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
                        div()
                            .border_t_1()
                            .border_color(border)
                            .child(preset_shortcut_row),
                    )
                    .children(conflict_banner),
            );

        let logging_enable_row = metric_switch_row(
            "hud-logging-enabled",
            "hud-logging-enabled-tip",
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
                tooltip: Some((
                    SharedString::new_static("hud-logging-shortcut-tip"),
                    self.labels.logging_shortcut_help.clone(),
                )),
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
                    .rounded(CAPSULE_RADIUS)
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
                        .rounded(CAPSULE_RADIUS)
                        .label(self.labels.logging_open_folder.clone())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_log_output_folder(cx);
                        })),
                )
                .child(
                    Button::new("hud-logging-reset-folder")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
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

        v_flex()
            .w_full()
            .gap_2()
            .child(layout_section)
            .child(shortcuts_section)
            .child(logging_section)
            .into_any_element()
    }

    pub(super) fn render_hardware_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let border = hairline_color(cx);
        let profile = self.active_mangohud();
        let show_gpu_select =
            self.env.gpus.len() > 1 || profile.gpu_selection != GpuSelection::AutoDedicated;

        let gpu_select_row = show_gpu_select.then(|| {
            field_row(
                RowState {
                    label: self.labels.gpu_selection_label.clone(),
                    tooltip: Some((
                        SharedString::new_static("hud-gpu-selection-tip"),
                        self.labels.gpu_selection_help.clone(),
                    )),
                    ..Default::default()
                },
                capsule_input_shell(cx)
                    .w_64()
                    .child(
                        Select::new(&self.gpu_select)
                            .id("hud-gpu-select")
                            .appearance(false)
                            .accessibility_label(self.labels.gpu_selection_label.clone())
                            .w_full(),
                    )
                    .into_any_element(),
                cx,
            )
        });

        let label_col = |title: SharedString,
                         input: &Entity<InputState>,
                         reset_id: &'static str,
                         empty: bool,
                         on_reset: ClickAction,
                         cx: &App| {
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
                        .child(
                            capsule_input_shell(cx)
                                .flex_1()
                                .child(Input::new(input).appearance(false).small()),
                        )
                        .when(!empty, |row| {
                            row.child(
                                Button::new(reset_id)
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .tooltip(self.labels.label_reset.clone())
                                    .on_click(move |ev, w, cx| on_reset(ev, w, cx)),
                            )
                        }),
                )
        };

        let labels_section = v_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .when(show_gpu_select, |col| {
                col.child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(self.labels.labels_override_label.clone()),
                        )
                        .child(info_button(
                            "hud-labels-override-info",
                            self.labels.labels_override_help.clone(),
                        )),
                )
            })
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
                        cx,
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
                        cx,
                    )),
            );

        let fps_label_row = field_row(
            RowState {
                label: self.labels.metric_fps_use_label.clone(),
                tooltip: Some((
                    SharedString::new_static("hud-metric-fps-use-label-tip"),
                    self.labels.metric_fps_use_label_help.clone(),
                )),
                ..Default::default()
            },
            Switch::new("hud-metric-fps-use-label")
                .checked(profile.fps_use_label)
                .disabled(!profile.fps)
                .accessibility_label(self.labels.metric_fps_use_label.clone())
                .on_change(cx.listener(|this, on: &bool, window, cx| {
                    this.edit_mangohud(window, cx, |p| {
                        p.fps_use_label = *on;
                    });
                }))
                .into_any_element(),
            cx,
        );

        let mut panel = group_panel(cx);
        if let Some(gpu_row) = gpu_select_row {
            panel = panel.child(gpu_row).child(
                div()
                    .border_t_1()
                    .border_color(border)
                    .child(labels_section),
            );
        } else {
            panel = panel.child(labels_section);
        }
        panel = panel.child(div().border_t_1().border_color(border).child(fps_label_row));

        let heading = if show_gpu_select {
            group_heading(self.labels.group_hardware.clone(), cx).into_any_element()
        } else {
            h_flex()
                .items_center()
                .gap_1()
                .pt_2()
                .pb_1()
                .child(irori_ui::style::caption(
                    self.labels.group_labels.clone(),
                    cx,
                ))
                .child(info_button(
                    "hud-labels-override-info",
                    self.labels.labels_override_help.clone(),
                ))
                .into_any_element()
        };

        v_flex()
            .w_full()
            .child(heading)
            .child(panel)
            .into_any_element()
    }
}
