//! Rendering helpers for [`ColorWheel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Corners, Div, Hsla, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, linear_color_stop,
    linear_gradient, px, rgb, transparent_black,
};

use super::math::{hs_to_wheel_offset, hsv_to_rgb, rgb_u32};
use super::{ColorWheel, ColorWheelReset, MAX_WHEEL_DIM_OPACITY, THUMB_SIZE_PX, WHEEL_SIZE_PX};

impl ColorWheel {
    fn render_disc(&self, current_color: Hsla, cx: &mut Context<Self>) -> impl IntoElement {
        let wheel_size = if self.compact { 126. } else { WHEEL_SIZE_PX };
        let radius = wheel_size * 0.5;
        let (dx, dy) = hs_to_wheel_offset(self.hue, self.sat, radius);
        let thumb_left = (radius + dx - THUMB_SIZE_PX * 0.5)
            .clamp(-THUMB_SIZE_PX * 0.25, wheel_size - THUMB_SIZE_PX * 0.75);
        let thumb_top = (radius + dy - THUMB_SIZE_PX * 0.5)
            .clamp(-THUMB_SIZE_PX * 0.25, wheel_size - THUMB_SIZE_PX * 0.75);
        let dim_opacity = ((1.0 - self.value) * MAX_WHEEL_DIM_OPACITY).clamp(0.0, 1.0);
        let wheel_bounds = self.wheel_bounds.clone();
        let wheel_image = self.wheel_image.clone();

        div()
            .id("color-wheel-disc")
            .debug_selector(|| "color-wheel-disc".into())
            .relative()
            .size(px(wheel_size))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.dragging = true;
                    this.pick_from_point(event.position, false, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if !this.dragging {
                    return;
                }
                if event.pressed_button == Some(MouseButton::Left) {
                    this.pick_from_point(event.position, false, window, cx);
                } else {
                    this.dragging = false;
                    this.emit_hex(true, window, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    if this.dragging {
                        this.dragging = false;
                        this.pick_from_point(event.position, true, window, cx);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.dragging {
                        this.dragging = false;
                        this.emit_hex(true, window, cx);
                    }
                }),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        wheel_bounds.set(bounds);
                        drop(window.paint_image(
                            bounds,
                            bounds,
                            Corners::all(px(radius)),
                            wheel_image.clone(),
                            0,
                            false,
                        ));
                    },
                )
                .size_full(),
            )
            .when(dim_opacity > 0.005, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded_full()
                        .bg(Hsla::black().opacity(dim_opacity)),
                )
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .border_2()
                    .border_color(Hsla::white().opacity(0.85)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(thumb_left))
                    .top(px(thumb_top))
                    .size(px(THUMB_SIZE_PX))
                    .rounded_full()
                    .bg(current_color)
                    .border_2()
                    .border_color(Hsla::white())
                    .shadow_sm(),
            )
    }

    fn render_brightness(
        &self,
        full_bright_color: Hsla,
        border: Hsla,
        muted_fg: Hsla,
        mono_font: SharedString,
    ) -> Div {
        let track = div()
            .relative()
            .w_full()
            .h_6()
            .flex()
            .items_center()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(9.))
                    .h_1p5()
                    .rounded_full()
                    .bg(linear_gradient(
                        90.0,
                        linear_color_stop(Hsla::black(), 0.0),
                        linear_color_stop(full_bright_color, 1.0),
                    ))
                    .border_1()
                    .border_color(border),
            )
            .child(
                div().absolute().inset_0().flex().items_center().child(
                    Slider::new(&self.value_slider)
                        .bg(transparent_black())
                        .accessibility_label(self.labels.brightness.clone()),
                ),
            );

        v_flex()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .child(self.labels.brightness.clone()),
                    )
                    .child(
                        div()
                            .font_family(mono_font)
                            .text_xs()
                            .text_color(muted_fg)
                            .child(self.value_pct_label.clone()),
                    ),
            )
            .child(track)
    }

    fn render_quick_swatches(
        &self,
        border: Hsla,
        hover_border: Hsla,
        muted_fg: Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut quick_row = h_flex().w_full().flex_wrap().gap_1p5();
        for swatch in &self.quick_swatches {
            let hex = swatch.hex.clone();
            let named = swatch.named.as_ref().map(|n| n.to_string());
            let tip = swatch.tooltip.clone();
            quick_row = quick_row.child(
                div()
                    .id(swatch.id.clone())
                    .w(px(19.))
                    .h(px(19.))
                    .rounded_full()
                    .bg(swatch.color)
                    .border_1()
                    .border_color(border)
                    .hover(move |s| s.border_color(hover_border))
                    .cursor_pointer()
                    .when_some(tip, |d, tip| {
                        d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.pick_swatch(&hex, named.clone(), window, cx);
                            cx.stop_propagation();
                        }),
                    ),
            );
        }

        v_flex()
            .w_full()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(self.labels.quick_swatches.clone()),
            )
            .child(quick_row)
    }
}

impl Render for ColorWheel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (border, muted_fg, warning, mono_font, hover_border) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.muted_foreground,
                theme.warning,
                theme.mono_font_family.clone(),
                theme.foreground,
            )
        };

        let (cr, cg, cb) = hsv_to_rgb(self.hue, self.sat, self.value);
        let current_color: Hsla = rgb(rgb_u32(cr, cg, cb)).into();
        let (fr, fg, fb) = hsv_to_rgb(self.hue, self.sat, 1.0);
        let full_bright_color: Hsla = rgb(rgb_u32(fr, fg, fb)).into();

        let (reset_disabled, reset_icon) = match &self.reset {
            ColorWheelReset::DefaultHex(default_hex) => (
                self.hex_raw.eq_ignore_ascii_case(default_hex),
                IconName::RotateCcw,
            ),
            ColorWheelReset::Clear { has_value } => (!*has_value, IconName::X),
        };
        let header_row = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .font_semibold()
                    .child(self.labels.title.clone()),
            )
            .child(
                Button::new("color-wheel-reset")
                    .ghost()
                    .xsmall()
                    .icon(reset_icon)
                    .disabled(reset_disabled)
                    .accessibility_label(self.labels.reset.clone())
                    .tooltip(self.labels.reset.clone())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.trigger_reset(window, cx);
                    })),
            );
        let hex_row = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(28.))
                    .h(px(24.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .bg(current_color)
                    .border_1()
                    .border_color(crate::surface::hairline_strong(cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(mono_font.clone())
                    .text_xs()
                    .child(
                        Input::new(&self.hex_input)
                            .xsmall()
                            .aria_label(self.labels.hex_input.clone()),
                    ),
            );

        let has_swatches = !self.quick_swatches.is_empty();
        v_flex()
            .w(px(248.))
            .gap_2p5()
            .items_center()
            .child(header_row)
            .child(self.render_disc(current_color, cx))
            .child(hex_row)
            .child(self.render_brightness(full_bright_color, border, muted_fg, mono_font))
            .when_some(self.contrast_note.clone(), |v, note| {
                v.child(div().w_full().text_xs().text_color(warning).child(note))
            })
            .when(has_swatches, |v| {
                v.child(self.render_quick_swatches(border, hover_border, muted_fg, cx))
            })
    }
}
