//! Non-generic 10-foot row, modal, badge, card, and slice helpers shared across
//! Big Picture overlays (Picker, Mod Hub, Quick Access, Performance Studio, and
//! Game Page).

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AbsoluteLength, AnyElement, App, Div, Hsla, Img, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Role, ScrollWheelEvent, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px, rems,
    transparent_black,
};
use irori_ui::components::RowClickFn;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use crate::colors::Colors;
use crate::layout::Metrics;
use crate::tab_rail::bp_modal_backdrop;

/// Logical width of the Quick Access and in-game side panels at 100% scale.
pub const BP_DRAWER_WIDTH: f32 = 28.125;

/// Index of `current` in `items`, defaulting to `0`.
pub fn slice_index<T: PartialEq>(items: &[T], current: &T) -> usize {
    items.iter().position(|x| x == current).unwrap_or(0)
}

/// Step `current` within `items` by `delta`, wrapping around.
pub fn cycle_slice<T: Copy + PartialEq>(items: &[T], current: T, delta: isize) -> T {
    if items.is_empty() {
        return current;
    }
    let next = (slice_index(items, &current) as isize + delta).rem_euclid(items.len() as isize);
    items.get(next as usize).copied().unwrap_or(current)
}

/// Extract a clean label from a `"Label: {placeholder}"` catalog entry across all 19 locales.
pub fn label_only(key: &str, placeholder: &str) -> SharedString {
    let raw = t_args(key, &[(placeholder, "")]);
    let trimmed = raw
        .trim()
        .trim_end_matches([':', '：', '%'])
        .trim()
        .trim_end_matches([':', '：'])
        .trim();
    SharedString::from(trimmed.to_string())
}

/// Truncating flex-1 label with explicit color.
pub fn bp_trunc(text: SharedString, color: Hsla) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_color(color)
        .child(text)
}

/// Truncating `text_xs` metadata line.
pub fn bp_subtext(text: SharedString, color: Hsla) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_xs()
        .text_color(color)
        .child(text)
}

/// Muted `text_sm` caption/description.
pub fn bp_muted(text: SharedString, c: Colors) -> Div {
    div().text_sm().text_color(c.muted_foreground).child(text)
}

/// Muted `text_xs` secondary note.
pub fn bp_muted_xs(text: SharedString, c: Colors) -> Div {
    div().text_xs().text_color(c.muted_foreground).child(text)
}

/// Circular indicator dot (`flex_shrink_0 rounded_full`).
pub fn bp_dot(size_rems: f32, color: Hsla) -> Div {
    div()
        .size(rems(size_rems))
        .rounded_full()
        .flex_shrink_0()
        .bg(color)
}

/// Modal heading (`text_xl font_extrabold`).
pub fn bp_title(text: SharedString, c: Colors) -> Div {
    div()
        .text_xl()
        .font_extrabold()
        .text_color(c.foreground)
        .child(text)
}

/// Bordered rounded `h_flex` container.
pub fn bp_h_box(radius: f32, bg: Hsla, border: Hsla) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .rounded(rems(radius))
        .bg(bg)
        .border_1()
        .border_color(border)
}

/// Bordered rounded `v_flex` container.
pub fn bp_v_box(radius: f32, bg: Hsla, border: Hsla) -> Div {
    v_flex()
        .w_full()
        .rounded(rems(radius))
        .bg(bg)
        .border_1()
        .border_color(border)
}

/// Compact capsule chip (`rounded_full px_2 py_0p5 text_xs font_semibold`).
pub fn bp_chip(label: SharedString, bg: Hsla, fg: Hsla) -> Div {
    bp_tag(label, bg, fg).rounded_full()
}

/// Standard centered 10-foot dialog container with stop-propagation click shield.
pub fn bp_modal_shell(
    id: &'static str,
    role: Role,
    aria: SharedString,
    width_rems: f32,
    m: Metrics,
    bg: Hsla,
    c: Colors,
) -> Stateful<Div> {
    bp_v_box(1.1, bg, c.foreground.opacity(0.16))
        .id(id)
        .role(role)
        .aria_label(aria)
        .w(rems(width_rems))
        .max_w(rems(m.width - 2.0 * m.gutter))
        .p_6()
        .gap_4()
        .when_else(
            c.hearth,
            |d| {
                d.bg(c.popover)
                    .rounded(c.radius)
                    .border_l_2()
                    .border_color(c.primary)
                    .shadow_md()
            },
            |d| d.shadow_2xl(),
        )
        .on_click(|_, _, cx| cx.stop_propagation())
}

/// Center `dialog` over the Big Picture viewport with a `fade_in` entrance.
pub fn bp_centered_overlay(anim_id: &'static str, dialog: AnyElement) -> AnyElement {
    bp_modal_backdrop(
        0.0,
        fade_in(anim_id, div().child(dialog)).into_any_element(),
    )
}

/// Opacity-tinted color selecting `dark` or `light` alpha from `c.background`.
pub fn bp_tint(color: Hsla, c: Colors, dark: f32, light: f32) -> Hsla {
    color.opacity(if c.background.l < 0.5 { dark } else { light })
}

/// Same selection hierarchy for the drawer tabs and the game rail. The
/// accent identifies a section. The opaque outline follows the cursor.
pub fn bp_section_style(
    el: Stateful<Div>,
    selected: bool,
    focused: bool,
    c: Colors,
) -> Stateful<Div> {
    let el = el
        .border_2()
        .border_color(transparent_black())
        .when(c.hearth, |d| d.rounded(rems(0.38)))
        .when(c.hearth && selected && !focused, |d| {
            d.border_color(c.primary)
        });
    if focused {
        el.bg(c.primary)
            .border_color(c.primary)
            .text_color(c.primary_foreground)
            .font_bold()
    } else if selected {
        el.bg(bp_tint(c.primary, c, 0.16, 0.12))
            .text_color(c.primary)
            .font_semibold()
    } else {
        el.text_color(c.muted_foreground)
            .hover(|s| s.bg(c.foreground.opacity(0.08)).text_color(c.foreground))
    }
}

/// Apply standard Big Picture focus ring and hover wash to a selectable menu row.
pub fn bp_selectable_style(
    el: Stateful<Div>,
    focused: bool,
    danger: bool,
    c: Colors,
) -> Stateful<Div> {
    let accent = if danger { c.danger } else { c.primary };
    let hover_bg = if danger {
        c.danger.opacity(0.14)
    } else {
        bp_tint(c.foreground, c, 0.08, 0.06)
    };
    let (bg, border, fg) = if focused {
        (
            bp_tint(accent, c, 0.18, 0.14),
            accent,
            if danger { c.danger } else { c.foreground },
        )
    } else {
        (
            bp_tint(c.foreground, c, 0.045, 0.035),
            bp_tint(c.foreground, c, 0.08, 0.10),
            if danger {
                c.danger.opacity(0.92)
            } else {
                c.foreground.opacity(0.88)
            },
        )
    };
    if c.hearth && focused && !danger {
        // Subtitles and accessories set their own ink. Keep the focus surface
        // dark and reserve solid accent fills for single-label primary actions.
        return el
            .rounded(rems(0.4))
            .bg(c.muted.blend(c.ring.opacity(0.045)))
            .border_2()
            .border_l_4()
            .border_color(c.ring)
            .text_color(c.foreground)
            .font_bold();
    }
    el.bg(bg)
        .when(c.hearth, |d| d.rounded(rems(0.4)))
        .border_color(border)
        .text_color(fg)
        .when(focused, |d| d.font_semibold())
        .when(!focused, |d| d.hover(move |s| s.bg(hover_bg)))
}

/// Focusable 10-foot card shell (`Role::MenuItem`) with 2px focus border and hover wash.
pub fn bp_card_shell(id: SharedString, focused: bool, c: Colors) -> Stateful<Div> {
    let (bg, border) = if focused {
        (bp_tint(c.primary, c, 0.16, 0.11), c.primary)
    } else {
        (
            bp_tint(c.foreground, c, 0.035, 0.03),
            bp_tint(c.foreground, c, 0.08, 0.10),
        )
    };
    bp_v_box(0.85, bg, border)
        .when(c.hearth, |d| {
            d.rounded(rems(0.42))
                .bg(if focused { c.muted } else { c.popover })
        })
        .id(id)
        .role(Role::MenuItem)
        .flex_1()
        .w_0()
        .border_2()
        .cursor_pointer()
        .when_else(
            c.hearth,
            |d| d.hover(move |s| s.bg(c.muted).border_color(c.ring)),
            |d| d.hover(|s| s.bg(c.foreground.opacity(0.08))),
        )
}

/// ON / OFF capsule pill for 10-foot toggle rows.
pub fn bp_toggle_pill(on: bool, c: Colors) -> Div {
    let (bg, fg, key) = if on {
        (c.primary, c.primary_foreground, "bigpicture.toggle.on")
    } else {
        (
            bp_tint(c.foreground, c, 0.10, 0.08),
            c.muted_foreground,
            "bigpicture.toggle.off",
        )
    };
    bp_chip(t(key), bg, fg).px_2p5().font_bold()
}

/// Compact rounded value + chevron chip for 10-foot stepper/picker rows.
pub fn bp_stepper_chip(val: SharedString, focused: bool, c: Colors) -> Div {
    let (bg, fg, chev) = if focused {
        (bp_tint(c.primary, c, 0.24, 0.18), c.foreground, c.primary)
    } else {
        (
            bp_tint(c.foreground, c, 0.08, 0.06),
            c.foreground.opacity(0.88),
            c.muted_foreground.opacity(0.7),
        )
    };
    h_flex()
        .flex_shrink_0()
        .max_w(rems(11.5))
        .px_2()
        .py_0p5()
        .gap_1()
        .items_center()
        .rounded(rems(0.45))
        .bg(bg)
        .child(bp_subtext(val, fg).font_semibold())
        .child(Icon::new(IconName::ChevronDown).xsmall().text_color(chev))
}

/// Compact rounded metadata badge (`px_2 py_0p5 text_xs font_semibold`).
pub fn bp_tag(label: SharedString, bg: Hsla, fg: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .px_2()
        .py_0p5()
        .rounded(rems(0.4))
        .bg(bg)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .child(label)
}

/// 1 px hairline divider separating groups in a 10-foot panel.
pub fn bp_divider(c: Colors) -> AnyElement {
    div()
        .w_full()
        .h(px(1.0))
        .my_1()
        .bg(bp_tint(c.foreground, c, 0.09, 0.11))
        .into_any_element()
}

/// Centered icon + message empty state for 10-foot panes.
pub fn bp_empty_state(icon: IconName, message: SharedString, c: Colors) -> AnyElement {
    v_flex()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .gap_2p5()
        .text_base()
        .text_color(c.muted_foreground)
        .when(c.hearth, |d| {
            d.px_4().text_center().text_color(c.foreground)
        })
        .child(
            Icon::new(icon)
                .large()
                .when(c.hearth, |i| i.text_color(c.primary)),
        )
        .child(message)
        .into_any_element()
}

/// 10-foot key-value metadata row (`muted` xs label left, `semibold` sm value right).
pub fn bp_meta_row(label: SharedString, val: SharedString, c: Colors) -> Div {
    h_flex()
        .w_full()
        .justify_between()
        .gap_3()
        .child(bp_muted_xs(label, c))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(c.foreground)
                .child(val),
        )
}

/// Centered thumbnail frame rendering `art` with `ObjectFit::Cover` or a fallback icon.
pub fn bp_art_box(
    art: Option<Img>,
    fallback: IconName,
    fallback_color: Hsla,
    bg: Hsla,
    radius: impl Into<AbsoluteLength>,
) -> Div {
    let radius = radius.into();
    let has_art = art.is_some();
    div()
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .when_some(art, |d, img| {
            d.child(img.size_full().rounded(radius).object_fit(ObjectFit::Cover))
        })
        .when(!has_art, |d| {
            d.child(Icon::new(fallback).small().text_color(fallback_color))
        })
}

/// Capsule 10-foot button with leading controller glyph (e.g. Cancel / Select).
pub fn bp_glyph_btn(
    id: &'static str,
    glyph_el: AnyElement,
    label: SharedString,
    primary: bool,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    let (bg, bd, fg) = if primary {
        (c.primary, transparent_black(), c.primary_foreground)
    } else {
        (
            c.foreground.opacity(0.08),
            c.foreground.opacity(0.12),
            c.foreground,
        )
    };
    bp_h_box(999.0, bg, bd)
        .id(id)
        .role(Role::Button)
        .w_auto()
        .h(rems(2.2))
        .gap_1p5()
        .cursor_pointer()
        .text_sm()
        .text_color(fg)
        .when(primary, |d| d.px_4().font_bold().hover(|s| s.opacity(0.92)))
        .when(!primary, |d| {
            d.px_3p5()
                .font_semibold()
                .hover(|s| s.bg(c.foreground.opacity(0.14)))
        })
        .child(glyph_el)
        .child(label)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

/// Equal-width 10-foot dialog action button (`flex_1`, `2.7 rem` tall).
pub fn bp_dialog_btn(
    id: &'static str,
    label: SharedString,
    focused: bool,
    danger: bool,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    let (bg, bd, fg) = match (focused, danger) {
        (true, true) => (c.danger, c.danger, c.primary_foreground),
        (true, false) => (c.primary, c.primary, c.primary_foreground),
        (false, true) => (c.danger.opacity(0.14), c.danger.opacity(0.45), c.danger),
        (false, false) => (c.foreground.opacity(0.06), c.border, c.foreground),
    };
    bp_h_box(0.65, bg, bd)
        .id(id)
        .role(Role::Button)
        .flex_1()
        .h(rems(2.7))
        .justify_center()
        .text_color(fg)
        .cursor_pointer()
        .font_semibold()
        .child(label)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

/// Shared scroll-wheel handler stepping the active Big Picture media source volume by +-5%.
pub fn bp_step_media_volume_wheel(e: &ScrollWheelEvent, window: &mut Window, cx: &mut App) {
    let dy = f32::from(e.delta.pixel_delta(window.line_height()).y);
    if dy.abs() < 0.01 {
        return;
    }
    cx.stop_propagation();
    let step = if dy > 0.0 { 5 } else { -5 };
    crate::media::step_bp_media_volume(step, cx);
}

/// Translucent bordered capsule pill for game facts on Home and Library headers.
pub fn meta_pill(
    label: SharedString,
    accent: Option<Hsla>,
    icon: Option<(IconName, Hsla)>,
    small: bool,
    c: Colors,
) -> Div {
    let (bg, border, fg) = match accent {
        Some(color) => (
            color.opacity(0.16),
            color.opacity(if small { 0.36 } else { 0.38 }),
            c.foreground,
        ),
        None => (
            c.foreground.opacity(if small { 0.09 } else { 0.1 }),
            c.foreground.opacity(if small { 0.12 } else { 0.14 }),
            c.foreground.opacity(if small { 0.8 } else { 0.88 }),
        ),
    };
    h_flex()
        .flex_shrink_0()
        .px_2p5()
        .py_0p5()
        .when(icon.is_some(), |d| d.gap_1p5().items_center())
        .rounded_full()
        .border_1()
        .bg(bg)
        .border_color(border)
        .text_color(fg)
        .map(|d| if small { d.text_xs() } else { d.text_sm() })
        .font_semibold()
        .when_some(icon, |d, (ic, color)| {
            d.child(Icon::new(ic).xsmall().text_color(color))
        })
        .child(label)
}

/// Green live-dot "Playing" capsule pill shared by game headers and cover tiles.
pub fn playing_badge(
    label: SharedString,
    bg: Hsla,
    border_alpha: f32,
    small: bool,
    green: Hsla,
    fg: Hsla,
) -> AnyElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(green.opacity(border_alpha))
        .map(|d| if small { d.text_xs() } else { d.text_sm() })
        .font_bold()
        .text_color(fg)
        .child(bp_dot(0.5, green))
        .child(label)
        .into_any_element()
}
