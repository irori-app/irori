//! Color palette swatch triggers and color section renderer for HudPanel.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, rems, rgb,
};
use irori_core::hud::{DEFAULT_FPS_COLOR_HIGH, DEFAULT_FPS_COLOR_LOW};
use irori_core::{HudColorPalette, ThemeHudColors};

use crate::widgets::{group_heading, group_panel};

use super::HudPanel;
use super::helpers::{ColorSlot, choice_button, metric_switch_row, palette_dots};

/// Clickable swatch + slot label trigger for the HUD color wheel popover so
/// clicking either the swatch or the name opens the picker.
#[derive(IntoElement)]
struct ColorTileTrigger {
    id: SharedString,
    color: Hsla,
    label: SharedString,
    tooltip: SharedString,
    selected: bool,
}

impl ColorTileTrigger {
    fn new(
        id: impl Into<SharedString>,
        color: Hsla,
        label: SharedString,
        tooltip: SharedString,
    ) -> Self {
        Self {
            id: id.into(),
            color,
            label,
            tooltip,
            selected: false,
        }
    }
}

impl Selectable for ColorTileTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for ColorTileTrigger {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let border = if self.selected {
            theme.ring
        } else {
            theme.border
        };
        let hover_fg = theme.foreground;
        let tip = self.tooltip;

        h_flex()
            .id(self.id)
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(
                div()
                    .w(px(20.))
                    .h(px(20.))
                    .flex_shrink_0()
                    .rounded(px(5.))
                    .bg(self.color)
                    .when(self.selected, |d| d.border_2())
                    .when(!self.selected, |d| d.border_1())
                    .border_color(border)
                    .hover(move |s| s.border_color(hover_fg)),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.label),
            )
    }
}

impl HudPanel {
    pub(super) fn render_colors_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let (border, bg, muted_fg, primary, success, warning, radius, mono_font) = {
            let t = cx.theme();
            (
                t.border,
                t.background,
                t.muted_foreground,
                t.primary,
                t.success,
                t.warning,
                t.radius,
                t.mono_font_family.clone(),
            )
        };
        let p = self.active_mangohud();
        let custom_colors_default = p.custom_colors == ThemeHudColors::default();

        let palette_header = h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(self.labels.palette_label.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(self.labels.palette_help.clone()),
                    ),
            )
            .when(p.palette == HudColorPalette::Custom, |row| {
                row.child(
                    Button::new("hud-colors-reset-all")
                        .ghost()
                        .xsmall()
                        .icon(IconName::RotateCcw)
                        .disabled(custom_colors_default)
                        .label(self.labels.color_reset_all.clone())
                        .on_click(cx.listener(|this, _, w, cx| this.reset_custom_colors(w, cx))),
                )
            });

        let palette_specs = [
            (
                "hud-palette-default",
                &self.labels.palette_mangohud_default,
                HudColorPalette::MangoHudDefault,
                0,
            ),
            (
                "hud-palette-sync",
                &self.labels.palette_sync_irori_theme,
                HudColorPalette::SyncIroriTheme,
                1,
            ),
            (
                "hud-palette-monochrome",
                &self.labels.palette_monochrome,
                HudColorPalette::Monochrome,
                2,
            ),
            (
                "hud-palette-custom",
                &self.labels.palette_custom,
                HudColorPalette::Custom,
                3,
            ),
        ];
        let mut palette_buttons = h_flex().w_full().flex_wrap().gap_2();
        for (id, label, palette, dot_ix) in palette_specs {
            palette_buttons = palette_buttons.child(
                choice_button(
                    id,
                    label.clone(),
                    p.palette == palette,
                    cx.listener(move |this, _, w, cx| {
                        if palette != HudColorPalette::Custom {
                            this.open_color_slot = None;
                        }
                        this.edit_mangohud(w, cx, |p| p.palette = palette);
                    }),
                )
                .flex_1()
                .min_w(rems(9.5))
                .child(palette_dots(self.display.palette_dots[dot_ix], border)),
            );
        }

        let mut panel = group_panel(cx).child(
            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .child(palette_header)
                .child(palette_buttons),
        );

        if p.palette == HudColorPalette::Custom {
            let render_tile = |slot: ColorSlot, cx: &mut Context<Self>| {
                let ix = slot as usize;
                let swatch = self.display.custom_swatches[ix];
                let wheel = self.color_wheel.clone();
                let is_open = self.open_color_slot == Some(slot);
                let popover = Popover::new(slot.popover_id())
                    .appearance(false)
                    .anchor(Anchor::TopLeft)
                    .open(is_open)
                    .trigger(ColorTileTrigger::new(
                        slot.trigger_id(),
                        swatch,
                        self.labels.color_slot_labels[ix].clone(),
                        self.labels.color_slot_tips[ix].clone(),
                    ))
                    .on_open_change(cx.listener(move |this, open: &bool, w, cx| {
                        this.on_color_popover_change(slot, *open, w, cx);
                    }))
                    .content(move |_, _, cx| irori_ui::surface::popover_frame(wheel.clone(), cx));

                h_flex()
                    .id(slot.id())
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .px_2p5()
                    .py_1p5()
                    .rounded(radius)
                    .bg(bg)
                    .border_1()
                    .border_color(if is_open { primary } else { border })
                    .child(div().flex_1().min_w_0().child(popover))
                    .child(
                        Input::new(&self.color_inputs[ix])
                            .small()
                            .prefix(
                                div()
                                    .text_xs()
                                    .font_family(mono_font.clone())
                                    .text_color(muted_fg)
                                    .child("#"),
                            )
                            .w(rems(6.2)),
                    )
            };

            let ratio = self.display.wcag_ratio;
            let low_contrast = self.display.low_contrast_notice.is_some();
            let (grade_text, grade_color) = if ratio >= 7.0 {
                (SharedString::new_static("AAA"), success)
            } else if ratio >= 4.5 {
                (SharedString::new_static("AA"), success)
            } else {
                (self.labels.color_contrast_low_badge.clone(), warning)
            };

            let wcag_card = h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_1p5()
                .rounded(radius)
                .bg(bg)
                .border_1()
                .border_color(if low_contrast { warning } else { border })
                .child(
                    v_flex()
                        .min_w_0()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .truncate()
                                .child(self.labels.color_contrast_label.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono_font.clone())
                                .font_semibold()
                                .child(self.display.wcag_ratio_label.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(grade_color.opacity(0.16))
                        .text_xs()
                        .font_semibold()
                        .text_color(grade_color)
                        .child(grade_text),
                );

            let surface_row = h_flex()
                .w_full()
                .gap_2p5()
                .child(render_tile(ColorSlot::Background, cx))
                .child(render_tile(ColorSlot::Text, cx))
                .child(wcag_card);

            let metric_rows = [
                [ColorSlot::Gpu, ColorSlot::Cpu, ColorSlot::Vram],
                [ColorSlot::Ram, ColorSlot::Engine, ColorSlot::Frametime],
                [ColorSlot::Io, ColorSlot::Battery, ColorSlot::Accent],
            ];
            let mut metrics_grid = v_flex().w_full().gap_2();
            for row_slots in metric_rows {
                metrics_grid = metrics_grid.child(
                    h_flex()
                        .w_full()
                        .gap_2p5()
                        .child(render_tile(row_slots[0], cx))
                        .child(render_tile(row_slots[1], cx))
                        .child(render_tile(row_slots[2], cx)),
                );
            }

            panel = panel.child(
                v_flex()
                    .w_full()
                    .border_t_1()
                    .border_color(border)
                    .px_4()
                    .py_3p5()
                    .gap_3p5()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted_fg)
                                    .child(self.labels.color_group_surface.clone()),
                            )
                            .child(surface_row),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted_fg)
                                    .child(self.labels.color_group_metrics.clone()),
                            )
                            .child(metrics_grid),
                    ),
            );
        }

        let (fps_low, fps_high) = p.effective_fps_color_thresholds();
        let thresholds_default =
            fps_low == DEFAULT_FPS_COLOR_LOW && fps_high == DEFAULT_FPS_COLOR_HIGH;
        let dot = |hex: u32| div().size(px(10.)).rounded_full().bg(rgb(hex));
        let dim = |text: SharedString| div().text_xs().text_color(muted_fg).child(text);

        let fps_threshold_row = v_flex()
            .w_full()
            .child(metric_switch_row(
                "hud-fps-color-change",
                self.labels.fps_color_change_label.clone(),
                self.display.fps_threshold_summary.clone(),
                p.fps_color_change,
                cx.listener(|this, on: &bool, w, cx| {
                    this.edit_mangohud(w, cx, |p| p.fps_color_change = *on)
                }),
                cx,
            ))
            .when(p.fps_color_change, |col| {
                col.child(
                    div().w_full().px_4().pb_3().child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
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
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_x_4()
                                    .gap_y_2()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(dot(0xB22222))
                                            .child(dim(SharedString::new_static("<=")))
                                            .child(
                                                Input::new(&self.fps_threshold_low_input)
                                                    .small()
                                                    .w_16(),
                                            )
                                            .child(dim(SharedString::new_static("FPS"))),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(dot(0xFDFD09))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family(mono_font.clone())
                                                    .text_color(muted_fg)
                                                    .child(self.display.fps_mid_start.clone()),
                                            )
                                            .child(dim(self.labels.fps_color_change_to.clone()))
                                            .child(
                                                Input::new(&self.fps_threshold_high_input)
                                                    .small()
                                                    .w_16(),
                                            )
                                            .child(dim(SharedString::new_static("FPS"))),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(dot(0x39F900))
                                            .child(dim(SharedString::new_static(">")))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family(mono_font.clone())
                                                    .font_semibold()
                                                    .child(self.display.fps_high_value.clone()),
                                            )
                                            .child(dim(SharedString::new_static("FPS"))),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .child(choice_button(
                                        "hud-fps-threshold-30-60",
                                        SharedString::new_static("30 / 60"),
                                        fps_low == 30 && fps_high == 60,
                                        cx.listener(|this, _, w, cx| {
                                            this.edit_mangohud(w, cx, |p| {
                                                p.set_fps_color_thresholds(30, 60)
                                            })
                                        }),
                                    ))
                                    .child(choice_button(
                                        "hud-fps-threshold-60-120",
                                        SharedString::new_static("60 / 120"),
                                        fps_low == 60 && fps_high == 120,
                                        cx.listener(|this, _, w, cx| {
                                            this.edit_mangohud(w, cx, |p| {
                                                p.set_fps_color_thresholds(60, 120)
                                            })
                                        }),
                                    ))
                                    .child(
                                        Button::new("hud-fps-threshold-reset")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::RotateCcw)
                                            .disabled(thresholds_default)
                                            .accessibility_label(
                                                self.labels.fps_color_change_reset.clone(),
                                            )
                                            .tooltip(self.labels.fps_color_change_reset.clone())
                                            .on_click(cx.listener(|this, _, w, cx| {
                                                this.edit_mangohud(w, cx, |p| {
                                                    p.set_fps_color_thresholds(
                                                        DEFAULT_FPS_COLOR_LOW,
                                                        DEFAULT_FPS_COLOR_HIGH,
                                                    );
                                                });
                                            })),
                                    ),
                            ),
                    ),
                )
            });

        panel = panel.child(
            div()
                .border_t_1()
                .border_color(border)
                .child(fps_threshold_row),
        );

        v_flex()
            .w_full()
            .child(group_heading(self.labels.group_colors.clone(), cx))
            .child(panel)
            .into_any_element()
    }
}
