//! Non-generic Big Picture 10-foot chrome helpers shared across Performance
//! Studio, Mod Hub, Game Page Overview, and Options: controller-navigated
//! `LB`/`RB` tab rail, toolbar chips, focusable cards, and semantic pills.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, div, px, relative, rems,
};
use irori_ui::components::RowClickFn;

use irori_ui::gamepad::{ControllerKind, GamepadInput};

use crate::colors::Colors;
use crate::glyphs::glyph;
use crate::row_helpers::{bp_chip, bp_h_box, bp_muted_xs, bp_tag, bp_tint, bp_v_box};

/// One tab entry rendered inside [`render_tab_rail`].
pub struct TabRailItem {
    pub id: SharedString,
    pub label: SharedString,
    pub icon: Option<Icon>,
    pub badge: Option<SharedString>,
    pub active: bool,
    pub on_click: RowClickFn,
}

/// Non-generic controller-navigated `LB`/`RB` tab rail used by Performance
/// Studio and Mod Hub.
pub fn render_tab_rail(
    id: &'static str,
    items: Vec<TabRailItem>,
    height_rems: f32,
    rail_bg: Hsla,
    kind: Option<ControllerKind>,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let bump = |input| {
        div()
            .px_1p5()
            .flex_shrink_0()
            .child(glyph(input, kind, c, cx))
    };
    bp_h_box(0.8, rail_bg, c.foreground.opacity(0.09))
        .id(id)
        .role(Role::TabList)
        .p_1()
        .gap_1()
        .child(bump(GamepadInput::PrevPage))
        .children(items.into_iter().map(|item| {
            let (active, on_click) = (item.active, item.on_click);
            let (bg, bd, fg) = if active {
                (
                    bp_tint(c.primary, c, 0.23, 0.17),
                    c.primary.opacity(0.68),
                    c.foreground,
                )
            } else {
                (
                    gpui_kit::transparent_black(),
                    gpui_kit::transparent_black(),
                    c.muted_foreground,
                )
            };
            bp_h_box(0.6, bg, bd)
                .w_0()
                .flex_1()
                .id(item.id)
                .role(Role::Tab)
                .aria_selected(active)
                .h(rems(height_rems))
                .px_2p5()
                .gap_1p5()
                .justify_center()
                .cursor_pointer()
                .text_sm()
                .text_color(fg)
                .when(active, |d| d.font_bold())
                .when(!active, |d| {
                    d.font_semibold()
                        .hover(|s| s.bg(c.foreground.opacity(0.08)).text_color(c.foreground))
                })
                .when_some(item.icon, |d, ic| {
                    d.child(ic.xsmall().text_color(if active {
                        c.primary
                    } else {
                        c.muted_foreground
                    }))
                })
                .child(div().min_w_0().truncate().child(item.label))
                .when_some(item.badge, |d, badge| {
                    d.child(bp_tag(badge, c.primary.opacity(0.24), c.foreground).px_1p5())
                })
                .on_click(move |ev, window, cx| on_click(ev, window, cx))
        }))
        .child(bump(GamepadInput::NextPage))
        .into_any_element()
}

/// Non-generic 10-foot toolbar chip button (`>= 2.1 rem` tall for Steam Deck).
pub fn bp_toolbar_chip(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    active: bool,
    glyph_el: Option<AnyElement>,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    bp_h_box(
        0.6,
        if active {
            c.primary.opacity(0.22)
        } else {
            c.foreground.opacity(0.07)
        },
        if active {
            c.primary.opacity(0.65)
        } else {
            c.foreground.opacity(0.10)
        },
    )
    .w_auto()
    .id(id)
    .role(Role::Button)
    .h(rems(2.1))
    .px_2p5()
    .gap_1p5()
    .cursor_pointer()
    .hover(|s| s.bg(c.foreground.opacity(0.12)))
    .text_xs()
    .font_semibold()
    .text_color(c.foreground)
    .when_some(glyph_el, |d, g| d.child(g))
    .child(Icon::new(icon).xsmall())
    .child(label)
    .on_click(move |ev, window, cx| on_click(ev, window, cx))
    .into_any_element()
}

/// Translucent tonal capsule pill for Big Picture cards and badges.
pub fn bp_pill(label: SharedString, tone: Hsla) -> Div {
    bp_chip(label, tone.opacity(0.16), tone).font_bold()
}

/// Neutral frosted capsule pill for tags and secondary metadata in Big Picture.
pub fn bp_neutral_pill(label: SharedString, c: Colors) -> Div {
    bp_chip(
        label,
        c.foreground.opacity(0.08),
        c.foreground.opacity(0.80),
    )
    .px_2p5()
    .border_1()
    .border_color(c.foreground.opacity(0.10))
}

/// Translucent bordered tonal capsule pill with contrast-checked accent ink.
pub fn bp_bordered_pill(
    label: SharedString,
    accent: Hsla,
    bg_alpha: f32,
    border_alpha: f32,
) -> Div {
    bp_chip(label, accent.opacity(bg_alpha), accent)
        .px_2p5()
        .border_1()
        .border_color(accent.opacity(border_alpha))
        .font_bold()
}

/// Center an overlay/modal element over the full Big Picture viewport.
pub fn bp_modal_backdrop(pb_rems: f32, inner: AnyElement) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .when(pb_rems > 0.0, |d| d.pb(rems(pb_rems)))
        .flex()
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

/// Shared bottom rail. The keyboard uses shrinkable hint labels so that
/// the final action stays inside the available width at larger text scales.
pub fn hint_bar(
    metrics: crate::layout::Metrics,
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
    keyboard_gap: Option<gpui_kit::Rems>,
) -> Stateful<Div> {
    h_flex()
        .id("bp-hints")
        .w_full()
        .flex_shrink_0()
        .h(rems(metrics.hints))
        .px(rems(metrics.gutter))
        .gap_6()
        .items_center()
        .overflow_hidden()
        .text_base()
        .child(
            h_flex()
                .gap_6()
                .when_some(keyboard_gap, |el, gap| el.min_w_0().gap(gap))
                .items_center()
                .children(left),
        )
        .when(!right.is_empty(), |d| {
            d.child(div().flex_1()).child(
                h_flex()
                    .flex_shrink_0()
                    .gap_6()
                    .items_center()
                    .children(right),
            )
        })
}

/// Popover surface background honoring system `reduce_transparency`.
pub fn bp_modal_surface(c: Colors, dark_alpha: f32, light_alpha: f32, cx: &App) -> Hsla {
    modal_fill(
        c,
        dark_alpha,
        light_alpha,
        irori_ui::theme::reduce_transparency(cx),
    )
}

pub(crate) fn modal_fill(c: Colors, dark_alpha: f32, light_alpha: f32, opaque: bool) -> Hsla {
    if opaque {
        c.popover
    } else if let Some(alpha) = c.pack_glass {
        c.popover.opacity(f32::from(alpha) / 255.)
    } else {
        bp_tint(c.popover, c, dark_alpha, light_alpha)
    }
}

/// Standard centered 10-foot dialog/sheet container.
pub fn bp_sheet_box(
    id: &'static str,
    role: Role,
    aria_label: SharedString,
    width_rems: f32,
    max_w_rems: f32,
    c: Colors,
) -> Stateful<Div> {
    bp_v_box(0.0, c.popover, c.border)
        .id(id)
        .role(role)
        .aria_label(aria_label)
        .w(rems(width_rems))
        .max_w(rems(max_w_rems.max(0.)))
        .rounded(c.radius_lg)
        .overflow_hidden()
        .shadow_lg()
        .on_click(|_, _, cx| cx.stop_propagation())
}

/// Uppercase bold section caption used above Big Picture option/card groups.
pub fn bp_section_cap(title: SharedString, color: Hsla) -> Div {
    div()
        .text_xs()
        .font_bold()
        .text_color(color)
        .child(SharedString::from(title.to_uppercase()))
}

/// Accent icon + uppercase section caption row shared by cards and preview panes.
pub fn bp_icon_cap(icon: IconName, title: SharedString, c: Colors) -> Div {
    h_flex()
        .items_center()
        .gap_1p5()
        .child(Icon::new(icon).xsmall().text_color(c.primary))
        .child(bp_section_cap(title, c.muted_foreground))
}

/// 10-foot value stepper badge with optional percentage fill track.
pub fn bp_stepper_control(
    val: SharedString,
    fill: Option<(f32, f32)>,
    focused: bool,
    c: Colors,
) -> AnyElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .when_some(fill, |d, (bar_w, pct)| {
            d.child(
                div()
                    .w(rems(bar_w))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(bp_tint(c.foreground, c, 0.14, 0.12))
                    .child(
                        div()
                            .w(rems(bar_w * pct.clamp(0.0, 1.0)))
                            .h_full()
                            .rounded_full()
                            .bg(c.primary),
                    ),
            )
        })
        .child(
            bp_h_box(
                0.55,
                bp_tint(c.foreground, c, 0.10, 0.08),
                if focused {
                    c.primary.opacity(0.55)
                } else {
                    c.foreground.opacity(0.14)
                },
            )
            .w_auto()
            .px_3()
            .py_1()
            .gap_1p5()
            .text_sm()
            .font_semibold()
            .text_color(c.foreground)
            .child(val)
            .child(
                Icon::new(IconName::ChevronDown)
                    .xsmall()
                    .text_color(c.muted_foreground),
            ),
        )
        .into_any_element()
}

/// 10-foot pill toggle switch with optional `"ON"` / `"OFF"` status label.
pub fn bp_toggle_switch(on: bool, show_label: bool, c: Colors) -> AnyElement {
    let track_bg = if on {
        c.primary
    } else {
        c.foreground.opacity(0.16)
    };
    let (w, h, knob, pad) = if show_label {
        (2.55, 1.35, 0.95, 3.0)
    } else {
        (2.35, 1.25, 0.9, 2.5)
    };
    let track = h_flex()
        .flex_shrink_0()
        .w(rems(w))
        .h(rems(h))
        .p(px(pad))
        .rounded_full()
        .bg(track_bg)
        .items_center()
        .map(|d| {
            if on {
                d.justify_end()
            } else {
                d.justify_start()
            }
        })
        .child(
            div()
                .size(rems(knob))
                .rounded_full()
                .bg(gpui_kit::white())
                .shadow_sm(),
        );
    if !show_label {
        return track.into_any_element();
    }
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_bold()
                .text_color(if on { c.primary } else { c.muted_foreground })
                .child(if on { "ON" } else { "OFF" }),
        )
        .child(track)
        .into_any_element()
}

/// Rounded-full 10-foot horizontal progress bar (`fraction` clamped `0..=1`).
pub fn bp_progress_bar(fraction: f32, height_rems: f32, fill_color: Hsla, c: Colors) -> Div {
    div()
        .w_full()
        .h(rems(height_rems))
        .rounded_full()
        .bg(c.foreground.opacity(0.14))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0.0, 1.0)))
                .rounded_full()
                .bg(fill_color),
        )
}

/// Tinted 10-foot status/alert banner with leading icon, title, and optional description.
pub fn bp_status_banner(
    icon: IconName,
    accent: Hsla,
    title: SharedString,
    desc: Option<SharedString>,
    c: Colors,
) -> Div {
    bp_h_box(0.8, accent.opacity(0.14), accent.opacity(0.42))
        .flex_shrink_0()
        .px_3p5()
        .py_2p5()
        .gap_3()
        .child(Icon::new(icon).small().flex_shrink_0().text_color(accent))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_bold()
                        .text_color(c.foreground)
                        .child(title),
                )
                .when_some(desc, |v, d| v.child(bp_muted_xs(d, c).line_clamp(2))),
        )
}

/// Selectable 10-foot capsule filter pill (active primary fill vs frosted neutral).
pub fn bp_filter_pill(
    id: &'static str,
    label: SharedString,
    active: bool,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    let (bg, bd, fg) = if active {
        (c.primary, c.primary, c.primary_foreground)
    } else {
        (
            bp_tint(c.foreground, c, 0.08, 0.06),
            gpui_kit::transparent_black(),
            c.muted_foreground,
        )
    };
    bp_h_box(999.0, bg, bd)
        .w_auto()
        .id(id)
        .px_3()
        .py_1()
        .cursor_pointer()
        .text_xs()
        .font_bold()
        .text_color(fg)
        .when(!active, |d| d.hover(|s| s.bg(c.foreground.opacity(0.14))))
        .child(label)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

/// Circular or capsule frosted 10-foot modal header button (`Reset`, `Close`, etc.).
pub fn bp_header_pill_btn(
    id: &'static str,
    icon: Option<IconName>,
    label: Option<SharedString>,
    glyph_el: Option<AnyElement>,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    let icon_only = label.is_none() && glyph_el.is_none();
    bp_h_box(
        999.0,
        bp_tint(c.foreground, c, 0.08, 0.06),
        c.foreground.opacity(0.10),
    )
    .w_auto()
    .id(id)
    .role(Role::Button)
    .when_some(label.clone(), |d, l| d.aria_label(l))
    .h(rems(2.15))
    .when(icon_only, |d| d.w(rems(2.15)).justify_center())
    .when(!icon_only, |d| d.px_3().gap_1p5())
    .cursor_pointer()
    .hover(|s| s.bg(c.foreground.opacity(0.14)))
    .text_sm()
    .when_some(glyph_el, |d, g| d.child(g))
    .when_some(icon, |d, ic| {
        d.child(if icon_only {
            Icon::new(ic).small()
        } else {
            Icon::new(ic).xsmall()
        })
    })
    .when_some(label, |d, l| d.child(l))
    .on_click(move |ev, window, cx| on_click(ev, window, cx))
    .into_any_element()
}
