//! Fine adjustments for accent hue and artwork opacity.
use crate::BpTuningView;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, relative, rems,
};
use irori_ui::{gamepad::GamepadInput, i18n::t};
use irori_ui_bigpicture::{
    Colors,
    glyphs::{active_kind, glyph},
    row_helpers::{bp_chip, bp_dot, bp_muted_xs},
    theme::looks::accent_from_hue,
};

const HUE_SEGMENTS: u16 = 36;
const OPACITY_SEGMENTS: u8 = 21;

impl BpTuningView {
    pub(super) fn render_backdrop_opacity_bar(
        &self,
        pct: u8,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let clamped = pct.min(100);
        let frac = f32::from(clamped) / 100.0;
        let segments = (0..OPACITY_SEGMENTS).map(|s| {
            let seg_pct = s.saturating_mul(5).min(100);
            let fill = c
                .primary
                .opacity(0.12 + 0.88 * (f32::from(seg_pct) / 100.0));
            div()
                .id(("bp-opacity-seg", s as usize))
                .flex_1()
                .h_full()
                .bg(fill)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(p) = this.picker.as_mut() {
                        p.backdrop_opacity_slider_focus = true;
                    }
                    this.editor_apply_backdrop_opacity(Some(seg_pct), cx);
                    this.host.refocus(window, cx);
                }))
        });

        let kind = active_kind(cx);
        let hint_row = h_flex()
            .items_center()
            .gap_1p5()
            .child(glyph(GamepadInput::Left, kind, c, cx))
            .child(glyph(GamepadInput::Right, kind, c, cx))
            .child(bp_muted_xs("±5%".into(), c))
            .child(glyph(GamepadInput::PrevPage, kind, c, cx))
            .child(glyph(GamepadInput::NextPage, kind, c, cx))
            .child(bp_muted_xs("±1%".into(), c));
        v_flex()
            .id("bp-backdrop-opacity-section")
            .w_full()
            .gap_2()
            .p_2p5()
            .rounded_xl()
            .border_2()
            .border_color(if focused {
                c.primary
            } else {
                c.border.opacity(0.6)
            })
            .bg(if focused {
                c.primary.opacity(0.08)
            } else {
                c.background.opacity(0.28)
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(bp_dot(0.85, c.primary.opacity(0.2 + 0.8 * frac)))
                            .child(
                                div()
                                    .text_sm()
                                    .min_w_0()
                                    .truncate()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(t("bigpicture.editor.backdrop_opacity_custom")),
                            )
                            .child(bp_chip(
                                SharedString::from(format!("{clamped}%")),
                                c.muted,
                                c.foreground,
                            )),
                    )
                    .child(hint_row),
            )
            .child(
                div()
                    .id("bp-backdrop-opacity-track-wrap")
                    .relative()
                    .w_full()
                    .h(rems(2.))
                    .flex()
                    .items_center()
                    .child(
                        h_flex()
                            .w_full()
                            .h(rems(1.125))
                            .rounded_full()
                            .overflow_hidden()
                            .border_1()
                            .border_color(c.foreground.opacity(0.18))
                            .children(segments),
                    )
                    .child(
                        div()
                            .id("bp-backdrop-opacity-thumb")
                            .absolute()
                            .left(relative(frac))
                            .ml(rems(-0.6875))
                            .size(rems(1.375))
                            .rounded_full()
                            .bg(c.primary)
                            .border_2()
                            .border_color(gpui_kit::white())
                            .shadow_md()
                            .when(focused, |d| d.size(rems(1.5)).ml(rems(-0.75))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_accent_hue_bar(
        &self,
        hue_deg: u16,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let deg = hue_deg % 360;
        let rgb = accent_from_hue(deg);
        let frac = deg as f32 / 360.0;
        let segments = (0..HUE_SEGMENTS).map(|s| {
            let slice_deg = s * (360 / HUE_SEGMENTS);
            let slice_color = accent_from_hue(slice_deg).hsla();
            div()
                .id(("bp-hue-seg", s as usize))
                .flex_1()
                .h_full()
                .bg(slice_color)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(p) = this.picker.as_mut() {
                        p.accent_hue_focus = true;
                    }
                    this.editor_apply_accent_hue(slice_deg, cx);
                    this.host.refocus(window, cx);
                }))
        });

        let kind = active_kind(cx);
        let hint_row = h_flex()
            .items_center()
            .gap_1p5()
            .child(glyph(GamepadInput::Left, kind, c, cx))
            .child(glyph(GamepadInput::Right, kind, c, cx))
            .child(bp_muted_xs(t("bigpicture.editor.accent_hue_slide"), c))
            .child(glyph(GamepadInput::PrevPage, kind, c, cx))
            .child(glyph(GamepadInput::NextPage, kind, c, cx))
            .child(bp_muted_xs(t("bigpicture.editor.accent_hue_fine"), c));
        v_flex()
            .id("bp-accent-hue-section")
            .w_full()
            .gap_2()
            .p_2p5()
            .rounded_xl()
            .border_2()
            .border_color(if focused {
                c.primary
            } else {
                c.border.opacity(0.6)
            })
            .bg(if focused {
                c.primary.opacity(0.08)
            } else {
                c.background.opacity(0.28)
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(bp_dot(0.85, rgb.hsla()))
                            .child(
                                div()
                                    .text_sm()
                                    .min_w_0()
                                    .truncate()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(t("bigpicture.editor.accent_hue")),
                            )
                            .child(bp_chip(
                                SharedString::from(format!("{deg}° · {}", rgb.hex())),
                                c.muted,
                                c.foreground,
                            )),
                    )
                    .child(hint_row),
            )
            .child(
                div()
                    .id("bp-accent-hue-track-wrap")
                    .relative()
                    .w_full()
                    .h(rems(2.))
                    .flex()
                    .items_center()
                    .child(
                        h_flex()
                            .w_full()
                            .h(rems(1.125))
                            .rounded_full()
                            .overflow_hidden()
                            .border_1()
                            .border_color(c.foreground.opacity(0.18))
                            .children(segments),
                    )
                    .child(
                        div()
                            .id("bp-accent-hue-thumb")
                            .absolute()
                            .left(relative(frac))
                            .ml(rems(-0.6875))
                            .size(rems(1.375))
                            .rounded_full()
                            .bg(rgb.hsla())
                            .border_2()
                            .border_color(gpui_kit::white())
                            .shadow_md()
                            .when(focused, |d| d.size(rems(1.5)).ml(rems(-0.75))),
                    ),
            )
            .into_any_element()
    }
}
